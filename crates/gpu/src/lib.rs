// SPDX-License-Identifier: GPL-3.0-only
//! Picks between Turnip + Zink (Adreno) and llvmpipe, and produces the matching Mesa
//! environment. Mesa itself is an upstream package; nothing of it is reimplemented here.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub type Env = BTreeMap<String, String>;

const FREEDRENO_ICD: &str = "share/vulkan/icd.d/freedreno_icd.aarch64.json";
/// Exported by libc++ 28 and newer; current Mesa builds import it.
const NEW_LIBCXX_SYMBOL: &[u8] = b"_ZNSt6__ndk113__hash_memoryEPKvm";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    TurnipZink,
    Llvmpipe,
}

impl Renderer {
    pub fn label(self) -> &'static str {
        match self {
            Self::TurnipZink => "Turnip + Zink",
            Self::Llvmpipe => "Software (llvmpipe)",
        }
    }
}

/// Qualcomm exposes the Adreno render device through KGSL on Android.
pub fn has_adreno(dev: &Path) -> bool {
    dev.join("kgsl-3d0").exists()
}

pub fn freedreno_icd(prefix: &Path) -> PathBuf {
    prefix.join(FREEDRENO_ICD)
}

/// Hardware rendering needs both the device and its Vulkan driver.
pub fn renderer(dev: &Path, prefix: &Path) -> Renderer {
    if has_adreno(dev) && freedreno_icd(prefix).is_file() {
        Renderer::TurnipZink
    } else {
        Renderer::Llvmpipe
    }
}

/// Mesa variables for the native (relocated Termux) runtime.
pub fn native_env(renderer: Renderer, prefix: &Path) -> Env {
    let mut env = Env::new();
    let mut set = |k: &str, v: String| env.insert(k.into(), v);
    set(
        "LIBGL_DRIVERS_PATH",
        prefix.join("lib/dri").display().to_string(),
    );
    match renderer {
        Renderer::TurnipZink => {
            set(
                "VK_ICD_FILENAMES",
                freedreno_icd(prefix).display().to_string(),
            );
            set("MESA_LOADER_DRIVER_OVERRIDE", "zink".into());
            set("GALLIUM_DRIVER", "zink".into());
        }
        Renderer::Llvmpipe => software(&mut set),
    }
    env
}

/// Android vendor GPU libraries do not work inside a glibc root filesystem, and the
/// distributions' Mesa has no KGSL backend, so the chroot renders in software.
pub fn chroot_env() -> Env {
    let mut env = Env::new();
    software(&mut |k, v| env.insert(k.into(), v));
    env
}

fn software(set: &mut dyn FnMut(&str, String) -> Option<String>) {
    set("LIBGL_ALWAYS_SOFTWARE", "true".into());
    // "swrast" is the loader module, "llvmpipe" the Gallium driver inside it.
    set("MESA_LOADER_DRIVER_OVERRIDE", "swrast".into());
    set("GALLIUM_DRIVER", "llvmpipe".into());
}

/// Settings of the stand-alone Termux setup, which always goes through Zink.
pub fn termux_env() -> Env {
    [
        ("MESA_NO_ERROR", "1"),
        ("MESA_GL_VERSION_OVERRIDE", "4.6"),
        ("MESA_GLES_VERSION_OVERRIDE", "3.2"),
        ("GALLIUM_DRIVER", "zink"),
        ("MESA_LOADER_DRIVER_OVERRIDE", "zink"),
        ("TU_DEBUG", "noconform"),
        ("ZINK_DESCRIPTORS", "lazy"),
        ("MESA_VK_WSI_PRESENT_MODE", "immediate"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect()
}

/// True when the installed Mesa needs a libc++ symbol that the installed libc++ lacks.
/// Every OpenGL client fails in that state, and apt does not notice on its own.
pub fn needs_newer_libcxx(prefix: &Path) -> bool {
    let lib = prefix.join("lib");
    let libcxx = lib.join("libc++_shared.so");
    if !libcxx.is_file() {
        return false;
    }
    let mut mesa: Vec<PathBuf> = std::fs::read_dir(&lib)
        .map(|dir| {
            dir.flatten()
                .map(|e| e.path())
                .filter(|p| is_gallium(p))
                .collect()
        })
        .unwrap_or_default();
    mesa.push(lib.join("libvulkan_freedreno.so"));
    mesa.iter().any(|p| contains(p, NEW_LIBCXX_SYMBOL)) && !contains(&libcxx, NEW_LIBCXX_SYMBOL)
}

fn is_gallium(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("libgallium-") && n.ends_with(".so"))
}

fn contains(path: &Path, needle: &[u8]) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = vec![0u8; 1 << 20];
    let mut kept = 0;
    loop {
        let Ok(n) = file.read(&mut buf[kept..]) else {
            return false;
        };
        if n == 0 {
            return false;
        }
        let end = kept + n;
        if buf[..end].windows(needle.len()).any(|w| w == needle) {
            return true;
        }
        // Keep an overlap for matches that straddle two reads.
        kept = end.min(needle.len() - 1);
        buf.copy_within(end - kept..end, 0);
    }
}

/// Marketing name for the GPU from `ro.hardware.egl` or the EGL vendor string.
pub fn vendor_label(egl: &str) -> &'static str {
    let egl = egl.to_ascii_lowercase();
    if egl.contains("adreno") {
        "Adreno (Snapdragon)"
    } else if egl.contains("mali") || egl.contains("meow") {
        "Mali (MediaTek/Exynos/Tensor)"
    } else if egl.contains("powervr") {
        "PowerVR"
    } else {
        "Unknown GPU"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let (dev, prefix) = (d.path().join("dev"), d.path().join("usr"));
        fs::create_dir_all(&dev).unwrap();
        fs::create_dir_all(prefix.join("lib")).unwrap();
        (d, dev, prefix)
    }

    #[test]
    fn hardware_rendering_needs_device_and_driver() {
        let (_d, dev, prefix) = tree();
        assert_eq!(renderer(&dev, &prefix), Renderer::Llvmpipe);
        fs::write(dev.join("kgsl-3d0"), "").unwrap();
        assert_eq!(renderer(&dev, &prefix), Renderer::Llvmpipe);
        fs::create_dir_all(prefix.join("share/vulkan/icd.d")).unwrap();
        fs::write(freedreno_icd(&prefix), "{}").unwrap();
        assert_eq!(renderer(&dev, &prefix), Renderer::TurnipZink);
        let env = native_env(Renderer::TurnipZink, &prefix);
        assert_eq!(env["GALLIUM_DRIVER"], "zink");
        assert!(!env.contains_key("LIBGL_ALWAYS_SOFTWARE"));
    }

    #[test]
    fn software_env_never_selects_a_vendor_driver() {
        for env in [
            native_env(Renderer::Llvmpipe, Path::new("/p")),
            chroot_env(),
        ] {
            assert_eq!(env["GALLIUM_DRIVER"], "llvmpipe");
            assert_eq!(env["MESA_LOADER_DRIVER_OVERRIDE"], "swrast");
            assert!(!env.contains_key("VK_ICD_FILENAMES"));
        }
    }

    #[test]
    fn detects_mesa_libcxx_mismatch() {
        let (_d, _dev, prefix) = tree();
        let lib = prefix.join("lib");
        assert!(!needs_newer_libcxx(&prefix));
        fs::write(lib.join("libc++_shared.so"), b"old").unwrap();
        assert!(!needs_newer_libcxx(&prefix));
        // Symbol placed across the 1 MiB read boundary.
        let mut mesa = vec![0u8; (1 << 20) - 10];
        mesa.extend_from_slice(NEW_LIBCXX_SYMBOL);
        fs::write(lib.join("libgallium-26.0.so"), &mesa).unwrap();
        assert!(needs_newer_libcxx(&prefix));
        fs::write(lib.join("libc++_shared.so"), NEW_LIBCXX_SYMBOL).unwrap();
        assert!(!needs_newer_libcxx(&prefix));
    }
}
