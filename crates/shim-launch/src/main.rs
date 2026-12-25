// SPDX-License-Identifier: GPL-3.0-only
//! `droiddesk-launch <android.package | action:name>`
//!
//! Desktop launchers run this both in the relocated Termux userspace (bionic) and inside the
//! Ubuntu/Kali chroot (glibc). A static, freestanding executable works in both. It connects to
//! the app's abstract socket, sends one line and exits.
#![no_std]
#![no_main]

use core::arch::{asm, global_asm};

const SOCKET: &[u8] = b"\0droiddesk.android-app-launcher";
const AF_UNIX: u16 = 1;
const SOCK_STREAM: usize = 1;
const SOCK_CLOEXEC: usize = 0o2000000;

#[cfg(target_arch = "aarch64")]
mod nr {
    pub const WRITE: usize = 64;
    pub const EXIT_GROUP: usize = 94;
    pub const SOCKET: usize = 198;
    pub const CONNECT: usize = 203;
}
#[cfg(target_arch = "x86_64")]
mod nr {
    pub const WRITE: usize = 1;
    pub const EXIT_GROUP: usize = 231;
    pub const SOCKET: usize = 41;
    pub const CONNECT: usize = 42;
}

/// # Safety
/// The arguments must be valid for system call `n`.
#[cfg(target_arch = "aarch64")]
unsafe fn syscall3(n: usize, a: usize, b: usize, c: usize) -> isize {
    let ret: isize;
    // SAFETY: Linux AArch64 convention: number in x8, arguments and result in x0..x2.
    unsafe {
        asm!("svc 0", in("x8") n, inlateout("x0") a as isize => ret, in("x1") b, in("x2") c, options(nostack))
    };
    ret
}

/// # Safety
/// The arguments must be valid for system call `n`.
#[cfg(target_arch = "x86_64")]
unsafe fn syscall3(n: usize, a: usize, b: usize, c: usize) -> isize {
    let ret: isize;
    // SAFETY: Linux x86-64 convention; rcx and r11 are clobbered by `syscall`.
    unsafe {
        asm!("syscall", inlateout("rax") n as isize => ret, in("rdi") a, in("rsi") b, in("rdx") c,
             lateout("rcx") _, lateout("r11") _, options(nostack))
    };
    ret
}

// The kernel enters with argc at the stack pointer; pass that address to Rust.
#[cfg(target_arch = "aarch64")]
global_asm!(".globl _start", "_start:", "mov x29, xzr", "mov x30, xzr", "mov x0, sp", "and sp, x0, #-16", "bl {}", sym start);
#[cfg(target_arch = "x86_64")]
global_asm!(".globl _start", "_start:", "xor ebp, ebp", "mov rdi, rsp", "and rsp, -16", "call {}", sym start);

#[repr(C)]
struct SockAddr {
    family: u16,
    path: [u8; 108],
}

fn exit(code: usize) -> ! {
    loop {
        // SAFETY: exit_group takes one integer and does not return.
        unsafe { syscall3(nr::EXIT_GROUP, code, 0, 0) };
    }
}

fn write_all(fd: usize, mut data: &[u8]) -> bool {
    while !data.is_empty() {
        // SAFETY: the pointer and length describe a live slice.
        let n = unsafe { syscall3(nr::WRITE, fd, data.as_ptr() as usize, data.len()) };
        if n <= 0 {
            return false;
        }
        data = data.get(n as usize..).unwrap_or(&[]);
    }
    true
}

fn fail(message: &[u8]) -> ! {
    write_all(2, message);
    exit(1)
}

/// # Safety
/// `stack` must be the initial process stack: argc followed by argc pointers to C strings.
unsafe extern "C" fn start(stack: *const usize) -> ! {
    // SAFETY: guaranteed by the kernel's process start-up layout.
    let (argc, arg) = unsafe { (*stack, *stack.add(2) as *const u8) };
    if argc != 2 {
        fail(b"usage: droiddesk-launch <android package | action:name>\n");
    }
    let mut request = [0u8; 256];
    let mut len = 0;
    loop {
        // SAFETY: argv strings are NUL-terminated and we stop at the terminator.
        let c = unsafe { *arg.add(len) };
        if c == 0 {
            break;
        }
        if len + 1 >= request.len()
            || !(c.is_ascii_alphanumeric() || c == b'.' || c == b'_' || c == b':')
        {
            fail(b"droiddesk-launch: invalid name\n");
        }
        if let Some(slot) = request.get_mut(len) {
            *slot = c;
        }
        len += 1;
    }
    if let Some(slot) = request.get_mut(len) {
        *slot = b'\n';
    }
    let mut addr = SockAddr {
        family: AF_UNIX,
        path: [0; 108],
    };
    for (to, from) in addr.path.iter_mut().zip(SOCKET) {
        *to = *from;
    }
    // SAFETY: plain integer arguments.
    let fd = unsafe { syscall3(nr::SOCKET, AF_UNIX as usize, SOCK_STREAM | SOCK_CLOEXEC, 0) };
    if fd < 0 {
        fail(b"droiddesk-launch: no socket\n");
    }
    // SAFETY: `addr` is a valid sockaddr_un and the length covers family plus name.
    if unsafe {
        syscall3(
            nr::CONNECT,
            fd as usize,
            &raw const addr as usize,
            2 + SOCKET.len(),
        )
    } < 0
    {
        fail(b"droiddesk-launch: DroidDesk is not running\n");
    }
    if !write_all(fd as usize, request.get(..=len).unwrap_or(&[])) {
        fail(b"droiddesk-launch: request failed\n");
    }
    exit(0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    exit(101)
}
