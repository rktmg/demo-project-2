// SPDX-License-Identifier: GPL-3.0-only
//! Some Android 5.4-derived kernels reject `close_range(3, UINT_MAX, 0)` with EINVAL, and GLib
//! then cannot spawn any process. Answering ENOSYS selects GLib's fallback for old kernels.
//!
//! Loaded into every process of the chroot, so it is freestanding: no std, no allocator, and
//! its only import is libc's errno accessor.
#![no_std]

use core::ffi::{c_int, c_uint};

const ENOSYS: c_int = 38;

extern "C" {
    fn __errno_location() -> *mut c_int;
}

/// Replacement for glibc's `close_range`.
#[no_mangle]
pub extern "C" fn close_range(_first: c_uint, _last: c_uint, _flags: c_int) -> c_int {
    // SAFETY: glibc guarantees a valid, thread-local pointer.
    unsafe { *__errno_location() = ENOSYS };
    -1
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
