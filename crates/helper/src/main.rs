// SPDX-License-Identifier: GPL-3.0-only
#![forbid(unsafe_code)]
fn main() -> std::process::ExitCode {
    droiddesk_helper::main(std::env::args_os().collect())
}
