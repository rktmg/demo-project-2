// SPDX-License-Identifier: GPL-3.0-only
//! `log` records to logcat under the tag "DroidDesk".
use std::ffi::{c_char, c_int, CString};

#[link(name = "log")]
extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

struct Logcat;

impl log::Log for Logcat {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        // Libraries are chatty at debug level; our own session output is wanted.
        metadata.level()
            <= if metadata.target().starts_with("droiddesk") {
                log::Level::Debug
            } else {
                log::Level::Warn
            }
    }
    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let priority = match record.level() {
            log::Level::Error => 6,
            log::Level::Warn => 5,
            log::Level::Info => 4,
            _ => 3,
        };
        let text = CString::new(record.args().to_string().replace('\0', "?")).unwrap_or_default();
        // SAFETY: both strings are NUL-terminated and live until the call returns.
        unsafe { __android_log_write(priority, c"DroidDesk".as_ptr(), text.as_ptr()) };
    }
    fn flush(&self) {}
}

pub fn install() {
    if log::set_logger(&Logcat).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
        std::panic::set_hook(Box::new(|info| log::error!("panic: {info}")));
    }
}
