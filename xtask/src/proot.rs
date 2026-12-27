// SPDX-License-Identifier: GPL-3.0-only
//! Builds PRoot and its loader from `vendor/proot` and `vendor/talloc`. These are C programs of
//! other people; this file only does what their makefiles do, without needing `make` or `awk`.
use crate::{read, write, Res};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Name of the release, and the start of the checksum of the source archive.
const VERSION: &str = "5.1.107-termux-f5d6c3bf";

const SOURCES: &str = "
cli/cli cli/proot cli/note
execve/enter execve/exit execve/shebang execve/elf execve/ldso execve/auxv execve/aoxp
path/binding path/glue path/canon path/f2fs-bug path/path path/proc path/temp
syscall/seccomp syscall/syscall syscall/chain syscall/enter syscall/exit syscall/early_exit
syscall/sysnum syscall/socket syscall/heap syscall/rlimit syscall/pipe_shadow syscall/netlink_fds
tracee/tracee tracee/mem tracee/reg tracee/event tracee/seccomp tracee/statx
ptrace/ptrace ptrace/user ptrace/wait
";

/// Runs a compiler and shows its words only if it fails.
fn run(c: &mut Command) -> Res<()> {
    match c.output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!("{c:?}: {}", String::from_utf8_lossy(&o.stderr))),
        Err(e) => Err(format!("{:?}: {e}", c.get_program())),
    }
}

pub struct Compiler {
    pub command: PathBuf,
    /// Options for linking a program.
    pub link: Vec<String>,
}

pub struct Built {
    pub proot: PathBuf,
    pub loader: PathBuf,
}

/// The list of sources above, and everything in `extension`, which the makefile names one by one.
fn sources(src: &Path) -> Res<Vec<PathBuf>> {
    let mut all: Vec<PathBuf> = SOURCES
        .split_whitespace()
        .map(|s| src.join(format!("{s}.c")))
        .collect();
    let makefile = String::from_utf8_lossy(&read(&src.join("GNUmakefile"))?).into_owned();
    for word in makefile.split(['\t', ' ', '\\', '\n']) {
        if let Some(name) = word
            .strip_suffix(".o")
            .filter(|n| n.starts_with("extension/"))
        {
            all.push(src.join(format!("{name}.c")));
        }
    }
    match all.iter().find(|f| !f.is_file()) {
        Some(f) => Err(format!("{} does not exist", f.display())),
        None => Ok(all),
    }
}

pub fn build(compiler: &Compiler, root: &Path, out: &Path) -> Res<Built> {
    let src = root.join("vendor/proot/src");
    let talloc = root.join("vendor/talloc");
    let objects = out.join("obj");
    let _ = std::fs::remove_dir_all(out);
    write(
        &out.join("build.h"),
        format!("#ifndef BUILD_H\n#define BUILD_H\n#undef VERSION\n#define VERSION \"{VERSION}\"\n#define HAVE_PROCESS_VM\n#define HAVE_SECCOMP_FILTER\n#endif\n").as_bytes(),
    )?;
    std::fs::create_dir_all(&objects).map_err(|e| e.to_string())?;
    let cc = |extra: &[&str]| {
        let mut c = Command::new(&compiler.command);
        c.current_dir(root)
            .args(["-D_FILE_OFFSET_BITS=64", "-D_GNU_SOURCE", "-O2", "-w"])
            // Set by some distributions; the loader has no C library to support it.
            .args(["-U_FORTIFY_SOURCE", "-fstack-protector-strong"])
            .arg(format!("-ffile-prefix-map={}=/src", root.display()));
        for include in [out, &src, &talloc] {
            c.arg("-I").arg(include);
        }
        c.args(extra);
        c
    };
    let object = |file: &Path| {
        let name = file.strip_prefix(root).unwrap_or(file).with_extension("o");
        objects.join(name.display().to_string().replace('/', "_"))
    };

    // Every C file on its own.
    let mut files = sources(&src)?;
    files.push(talloc.join("talloc.c"));
    let next = AtomicUsize::new(0);
    let failure = std::sync::Mutex::new(None);
    eprintln!("compiling PRoot ({} files)", files.len());
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, usize::from) {
            s.spawn(|| {
                while let Some(file) = files.get(next.fetch_add(1, Ordering::SeqCst)) {
                    let mut c = cc(&["-fPIE", "-DPROOT_UNBUNDLE_LOADER=\".\"", "-c"]);
                    c.arg(file).arg("-o").arg(object(file));
                    if let Err(e) = run(&mut c) {
                        *failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                    }
                }
            });
        }
    });
    if let Some(e) = failure.into_inner().unwrap_or_else(|e| e.into_inner()) {
        return Err(e);
    }

    // The loader: a tiny program without a C library, at an address that nothing else uses.
    let macros = cc(&["-E", "-dM", "-DNO_LIBC_HEADER"])
        .arg(src.join("arch.h"))
        .output()
        .map_err(|e| e.to_string())?;
    let macros = String::from_utf8_lossy(&macros.stdout).into_owned();
    let define = |name: &str| {
        macros
            .lines()
            .find_map(|l| {
                l.strip_prefix("#define ")?
                    .strip_prefix(name)?
                    .strip_prefix(' ')
            })
            .map(str::trim)
    };
    let address = define("LOADER_ADDRESS").ok_or("this processor is not supported by PRoot")?;
    let mut parts = vec![];
    for name in ["loader.c", "assembly.S"] {
        let file = src.join("loader").join(name);
        let mut c = cc(&["-fPIC", "-ffreestanding", "-fno-stack-protector", "-c"]);
        c.args(
            define("LOADER_ARCH_CFLAGS")
                .unwrap_or_default()
                .split_whitespace(),
        );
        parts.push(object(&file));
        run(c.arg(&file).arg("-o").arg(object(&file)))?;
    }
    let loader = out.join("loader");
    run(Command::new(&compiler.command)
        .args(["-static", "-nostdlib"])
        .arg(format!(
            "-Wl,--build-id=none,-Ttext={address},-z,noexecstack,-z,max-page-size=16384"
        ))
        // Android's compiler turns this off for API 28. The headers and the code, which lie
        // 128 GB apart, would then share one segment, and the file would be as long.
        .arg("-Wl,--rosegment")
        .arg("-o")
        .arg(&loader)
        .args(&parts))?;

    // PRoot itself needs to know where one function of the loader is.
    let image = read(&loader)?;
    let symbol = |name: &str| symbol(&image, name).ok_or(format!("the loader has no {name}"));
    let offset = match symbol("pokedata_workaround") {
        Ok(at) => at as i64 - symbol("_start")? as i64,
        // Only on processors that need it.
        Err(_) => -(symbol("_start")? as i64),
    };
    let info = out.join("loader-info.c");
    write(
        &info,
        format!("#include <unistd.h>\nconst ssize_t offset_to_pokedata_workaround = {offset};\n")
            .as_bytes(),
    )?;
    let info_object = objects.join("loader-info.o");
    run(cc(&["-fPIE", "-c"]).arg(&info).arg("-o").arg(&info_object))?;
    let proot = out.join("proot");
    run(Command::new(&compiler.command)
        .args(["-pie", "-s"])
        .arg("-Wl,--build-id=none,-z,noexecstack,-z,relro,-z,now")
        .arg("-o")
        .arg(&proot)
        .args(files.iter().map(|f| object(f)))
        .arg(&info_object)
        .args(&compiler.link))?;
    write(&loader, &strip(&image))?;
    Ok(Built { proot, loader })
}

fn number(data: &[u8], at: usize, size: usize) -> Option<u64> {
    let mut bytes = [0; 8];
    bytes[..size].copy_from_slice(data.get(at..at + size)?);
    Some(u64::from_le_bytes(bytes))
}

/// Value of a symbol in a 64-bit ELF file.
fn symbol(elf: &[u8], wanted: &str) -> Option<u64> {
    let sections = number(elf, 0x28, 8)? as usize;
    let count = number(elf, 0x3c, 2)? as usize;
    let section = |i: usize| sections + i * 64;
    const SYMBOLS: u64 = 2;
    let table = (0..count)
        .map(section)
        .find(|s| number(elf, s + 4, 4) == Some(SYMBOLS))?;
    let names = section(number(elf, table + 0x28, 4)? as usize);
    let names = number(elf, names + 0x18, 8)? as usize;
    let (start, size) = (
        number(elf, table + 0x18, 8)? as usize,
        number(elf, table + 0x20, 8)? as usize,
    );
    (0..size / 24).map(|i| start + i * 24).find_map(|s| {
        let name = elf.get(names + number(elf, s, 4)? as usize..)?;
        let name = name.split(|b| *b == 0).next()?;
        (name == wanted.as_bytes()).then(|| number(elf, s + 8, 8))?
    })
}

/// Without the table of sections, which nothing reads at run time and which names local files.
fn strip(elf: &[u8]) -> Vec<u8> {
    let field = |at, size| number(elf, at, size).unwrap_or_default() as usize;
    let end = (0..field(0x38, 2))
        .map(|i| field(0x20, 8) + i * 56)
        .map(|p| field(p + 8, 8) + field(p + 0x20, 8))
        .max()
        .unwrap_or(elf.len());
    let mut out = elf[..end.clamp(64, elf.len())].to_vec();
    out[0x28..0x30].fill(0);
    out[0x3c..0x40].fill(0);
    out
}
