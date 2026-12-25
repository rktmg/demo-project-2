// SPDX-License-Identifier: GPL-3.0-only
//! `LD_PRELOAD` library for the relocated Termux userspace.
//!
//! Termux packages contain `/data/data/com.termux/files/usr` as an absolute path. Another app
//! may not read that directory, so path-taking libc calls are interposed and redirected.
//!
//! This crate is `unsafe` by nature: it *is* a C ABI. Every exported function only translates
//! its path arguments and forwards to the next definition of the same symbol.

pub mod rewrite;

use libc::{c_char, c_int, c_void, mode_t, size_t, ssize_t, AT_FDCWD, O_CREAT};
use rewrite::{Buffer, Roots};
use std::ffi::CStr;
use std::sync::atomic::{AtomicPtr, Ordering};

/// Used when a program clears its environment and `DROIDDESK_PREFIX` is gone.
const DEFAULT_PREFIX: &[u8] = b"/data/data/com.orailnoor.droiddesk/files/usr";

fn env(name: &CStr) -> Option<&'static [u8]> {
    // SAFETY: `name` is NUL-terminated. The returned string stays valid as long as nobody calls
    // setenv concurrently, the same assumption libc itself makes; it is copied right away.
    let value = unsafe { libc::getenv(name.as_ptr()) };
    if value.is_null() {
        return None;
    }
    // SAFETY: getenv returns a NUL-terminated string.
    Some(unsafe { CStr::from_ptr(value) }.to_bytes()).filter(|v| !v.is_empty())
}

fn roots() -> Roots<'static> {
    Roots {
        prefix: env(c"DROIDDESK_PREFIX").unwrap_or(DEFAULT_PREFIX),
        tmp: env(c"TMPDIR"),
    }
}

/// Translates `path`; the result points either to `path` or into `buf`.
fn map(path: *const c_char, buf: &mut Buffer) -> *const c_char {
    if path.is_null() {
        return path;
    }
    // SAFETY: the caller passed this pointer to a libc function that requires a C string.
    let bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
    if rewrite::rewrite(bytes, &roots(), buf) {
        buf.as_ptr()
    } else {
        path
    }
}

/// Relative names below an explicit directory descriptor are not ours to touch.
fn map_at(dir: c_int, path: *const c_char, buf: &mut Buffer) -> *const c_char {
    if dir == AT_FDCWD {
        map(path, buf)
    } else {
        path
    }
}

fn map_target(path: *const c_char, buf: &mut Buffer) -> *const c_char {
    if path.is_null() {
        return path;
    }
    // SAFETY: see `map`.
    let bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
    if rewrite::rewrite_link_target(bytes, &roots(), buf) {
        buf.as_ptr()
    } else {
        path
    }
}

/// Lazily resolved next definition of a symbol.
struct Next {
    name: &'static CStr,
    /// Tried when the C library has no such symbol (the `64` variants).
    fallback: Option<&'static CStr>,
    ptr: AtomicPtr<c_void>,
}

impl Next {
    const fn new(name: &'static CStr, fallback: Option<&'static CStr>) -> Self {
        Self {
            name,
            fallback,
            ptr: AtomicPtr::new(std::ptr::null_mut()),
        }
    }
    fn get(&self) -> *mut c_void {
        let known = self.ptr.load(Ordering::Acquire);
        if !known.is_null() {
            return known;
        }
        // SAFETY: names are valid C strings; RTLD_NEXT finds the definition after this library.
        let mut found = unsafe { libc::dlsym(libc::RTLD_NEXT, self.name.as_ptr()) };
        if let (true, Some(fallback)) = (found.is_null(), self.fallback) {
            // SAFETY: as above.
            found = unsafe { libc::dlsym(libc::RTLD_NEXT, fallback.as_ptr()) };
        }
        if found.is_null() {
            std::process::abort();
        }
        self.ptr.store(found, Ordering::Release);
        found
    }
}

/// Defines `extern "C"` wrappers. `[path]` marks arguments that go through the given mapper.
macro_rules! forward {
    ($($name:ident $(or $fallback:literal)? ( $($arg:ident : $ty:ty $([$mapper:ident $(($dir:ident))?])?),* ) -> $ret:ty;)*) => {$(
        /// # Safety
        /// Same contract as the libc function of this name.
        #[no_mangle]
        pub unsafe extern "C" fn $name($($arg: $ty),*) -> $ret {
            static NEXT: Next = Next::new(
                // SAFETY: the literal ends with exactly one NUL byte.
                unsafe { CStr::from_bytes_with_nul_unchecked(concat!(stringify!($name), "\0").as_bytes()) },
                forward!(@fallback $($fallback)?),
            );
            // SAFETY: `NEXT` is libc's function with this very signature.
            let next: unsafe extern "C" fn($($ty),*) -> $ret = unsafe { std::mem::transmute(NEXT.get()) };
            $( $( let mut buf = Buffer::new(); let $arg = $mapper($($dir,)? $arg, &mut buf); )? )*
            // SAFETY: arguments come from the caller; translated paths are NUL-terminated and
            // live in this stack frame until the call returns.
            unsafe { next($($arg),*) }
        }
    )*};
    (@fallback) => { None };
    (@fallback $f:literal) => { Some($f) };
}

type Stat = c_void;

forward! {
    fopen(path: *const c_char [map], mode: *const c_char) -> *mut c_void;
    fopen64 or c"fopen" (path: *const c_char [map], mode: *const c_char) -> *mut c_void;
    stat(path: *const c_char [map], out: *mut Stat) -> c_int;
    stat64 or c"stat" (path: *const c_char [map], out: *mut Stat) -> c_int;
    lstat(path: *const c_char [map], out: *mut Stat) -> c_int;
    lstat64 or c"lstat" (path: *const c_char [map], out: *mut Stat) -> c_int;
    fstatat(dir: c_int, path: *const c_char [map_at(dir)], out: *mut Stat, flags: c_int) -> c_int;
    fstatat64 or c"fstatat" (dir: c_int, path: *const c_char [map_at(dir)], out: *mut Stat, flags: c_int) -> c_int;
    access(path: *const c_char [map], mode: c_int) -> c_int;
    faccessat(dir: c_int, path: *const c_char [map_at(dir)], mode: c_int, flags: c_int) -> c_int;
    mkdir(path: *const c_char [map], mode: mode_t) -> c_int;
    mkdirat(dir: c_int, path: *const c_char [map_at(dir)], mode: mode_t) -> c_int;
    chmod(path: *const c_char [map], mode: mode_t) -> c_int;
    fchmodat(dir: c_int, path: *const c_char [map_at(dir)], mode: mode_t, flags: c_int) -> c_int;
    chown(path: *const c_char [map], uid: libc::uid_t, gid: libc::gid_t) -> c_int;
    lchown(path: *const c_char [map], uid: libc::uid_t, gid: libc::gid_t) -> c_int;
    fchownat(dir: c_int, path: *const c_char [map_at(dir)], uid: libc::uid_t, gid: libc::gid_t, flags: c_int) -> c_int;
    unlink(path: *const c_char [map]) -> c_int;
    unlinkat(dir: c_int, path: *const c_char [map_at(dir)], flags: c_int) -> c_int;
    rmdir(path: *const c_char [map]) -> c_int;
    rename(old: *const c_char [map], new: *const c_char [map]) -> c_int;
    renameat(old_dir: c_int, old: *const c_char [map_at(old_dir)], new_dir: c_int, new: *const c_char [map_at(new_dir)]) -> c_int;
    renameat2(old_dir: c_int, old: *const c_char [map_at(old_dir)], new_dir: c_int, new: *const c_char [map_at(new_dir)], flags: libc::c_uint) -> c_int;
    readlink(path: *const c_char [map], out: *mut c_char, len: size_t) -> ssize_t;
    readlinkat(dir: c_int, path: *const c_char [map_at(dir)], out: *mut c_char, len: size_t) -> ssize_t;
    symlink(target: *const c_char [map_target], link: *const c_char [map]) -> c_int;
    symlinkat(target: *const c_char [map_target], dir: c_int, link: *const c_char [map_at(dir)]) -> c_int;
    link(old: *const c_char [map], new: *const c_char [map]) -> c_int;
    linkat(old_dir: c_int, old: *const c_char [map_at(old_dir)], new_dir: c_int, new: *const c_char [map_at(new_dir)], flags: c_int) -> c_int;
    utimensat(dir: c_int, path: *const c_char [map_at(dir)], times: *const libc::timespec, flags: c_int) -> c_int;
    utimes(path: *const c_char [map], times: *const libc::timeval) -> c_int;
    lutimes(path: *const c_char [map], times: *const libc::timeval) -> c_int;
    mknod(path: *const c_char [map], mode: mode_t, dev: libc::dev_t) -> c_int;
    mknodat(dir: c_int, path: *const c_char [map_at(dir)], mode: mode_t, dev: libc::dev_t) -> c_int;
    mkfifo(path: *const c_char [map], mode: mode_t) -> c_int;
    mkfifoat(dir: c_int, path: *const c_char [map_at(dir)], mode: mode_t) -> c_int;
    dlopen(path: *const c_char [map], flags: c_int) -> *mut c_void;
}

/// `open` is variadic in C. On AArch64 and x86-64 Linux/Android an integer variadic argument is
/// passed exactly like a named one, so reading it as a third parameter is sound; it only has a
/// meaning with `O_CREAT` and is dropped otherwise.
macro_rules! forward_open {
    ($($name:ident or $fallback:literal ( $($dir:ident)? ))*) => {$(
        /// # Safety
        /// Same contract as the libc function of this name.
        #[no_mangle]
        pub unsafe extern "C" fn $name($($dir: c_int,)? path: *const c_char, flags: c_int, mode: mode_t) -> c_int {
            static NEXT: Next = Next::new(
                // SAFETY: the literal ends with exactly one NUL byte.
                unsafe { CStr::from_bytes_with_nul_unchecked(concat!(stringify!($name), "\0").as_bytes()) },
                Some($fallback),
            );
            let next: unsafe extern "C" fn($(forward_open!(@int $dir),)? *const c_char, c_int, ...) -> c_int =
                // SAFETY: libc's function of this name; see the note on variadics above.
                unsafe { std::mem::transmute(NEXT.get()) };
            let mut buf = Buffer::new();
            let path = forward_open!(@map $($dir)?, path, buf);
            let mode = if flags & (O_CREAT | libc::O_TMPFILE) != 0 { mode } else { 0 };
            // SAFETY: the path is valid until the call returns; mode is promoted like in C.
            unsafe { next($($dir,)? path, flags, mode as libc::c_uint) }
        }
    )*};
    (@int $dir:ident) => { c_int };
    (@map $dir:ident, $path:ident, $buf:ident) => { map_at($dir, $path, &mut $buf) };
    (@map , $path:ident, $buf:ident) => { map($path, &mut $buf) };
}

forward_open! {
    open or c"open" ()
    open64 or c"open" ()
    openat or c"openat" (dir)
    openat64 or c"openat" (dir)
}

/// Redirects clients of Termux's or `/tmp`'s X11 socket to the embedded server.
///
/// # Safety
/// Same contract as connect(2).
#[no_mangle]
pub unsafe extern "C" fn connect(
    fd: c_int,
    addr: *const libc::sockaddr,
    len: libc::socklen_t,
) -> c_int {
    static NEXT: Next = Next::new(c"connect", None);
    let next: unsafe extern "C" fn(c_int, *const libc::sockaddr, libc::socklen_t) -> c_int =
        // SAFETY: libc's connect has this signature.
        unsafe { std::mem::transmute(NEXT.get()) };
    let mut un = std::mem::MaybeUninit::<libc::sockaddr_un>::zeroed();
    let offset = std::mem::offset_of!(libc::sockaddr_un, sun_path);
    let size = (len as usize).min(std::mem::size_of::<libc::sockaddr_un>());
    // SAFETY: the kernel would read the same `len` bytes; the family field is checked first.
    let is_path = !addr.is_null()
        && size > offset
        && unsafe { (*addr).sa_family } == libc::AF_UNIX as libc::sa_family_t;
    if is_path {
        // SAFETY: `size` bytes are readable at `addr` and fit into `un`; zeroed memory is a
        // valid sockaddr_un, so it is initialised either way.
        let un = unsafe {
            std::ptr::copy_nonoverlapping(addr.cast::<u8>(), un.as_mut_ptr().cast::<u8>(), size);
            un.assume_init_mut()
        };
        let path: Vec64 = Vec64::from_chars(&un.sun_path[..size - offset]);
        for known in [
            &b"/data/data/com.termux/files/usr/tmp/.X11-unix/X"[..],
            b"/tmp/.X11-unix/X",
        ] {
            let Some(display) = path.as_bytes().strip_prefix(known) else {
                continue;
            };
            let roots = roots();
            let mut out = [0u8; 108];
            let dir = roots.tmp.unwrap_or(roots.prefix);
            let mut at = 0;
            for part in [dir, b"/.X11-unix/X", display] {
                if at + part.len() >= out.len() {
                    // Does not fit into sun_path; let the original address fail normally.
                    // SAFETY: unchanged caller arguments.
                    return unsafe { next(fd, addr, len) };
                }
                out[at..at + part.len()].copy_from_slice(part);
                at += part.len();
            }
            for (to, from) in un.sun_path.iter_mut().zip(out) {
                *to = from as c_char;
            }
            // SAFETY: `un` is a fully initialised address of this length.
            return unsafe {
                next(
                    fd,
                    std::ptr::from_ref(un).cast(),
                    (offset + at + 1) as libc::socklen_t,
                )
            };
        }
    }
    // SAFETY: unchanged caller arguments.
    unsafe { next(fd, addr, len) }
}

/// Socket path up to its NUL, on the stack.
struct Vec64 {
    data: [u8; 108],
    len: usize,
}
impl Vec64 {
    fn from_chars(chars: &[c_char]) -> Self {
        let mut out = Self {
            data: [0; 108],
            len: 0,
        };
        for c in chars.iter().take_while(|c| **c != 0).take(108) {
            // `c_char` is signed on x86 and unsigned on ARM.
            #[allow(clippy::unnecessary_cast)]
            {
                out.data[out.len] = *c as u8;
            }
            out.len += 1;
        }
        out
    }
    fn as_bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }
}
