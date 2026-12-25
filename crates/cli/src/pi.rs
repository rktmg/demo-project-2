// SPDX-License-Identifier: GPL-3.0-only
//! The phone as a monitor: runs on a Raspberry Pi or other computer that gets its network from
//! the phone's USB tethering, where the phone is the gateway.
use droiddesk_core::{Error, IoContext, Result};
use droiddesk_process::{self as process, CancelToken};
use std::net::Ipv4Addr;
use std::time::Duration;

/// 16-bit colour and strong compression suit a Pi Zero. The viewer's menu is on F8.
const VIEWER_OPTIONS: [&str; 8] = [
    "-FullScreen",
    "-QualityLevel",
    "4",
    "-CompressLevel",
    "9",
    "-LowColorLevel",
    "1",
    "-MenuKey=F8",
];

/// Gateway of the default route with the lowest metric in `/proc/net/route`.
fn gateway(table: &str) -> Option<Ipv4Addr> {
    table
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let hex = |i: usize| u32::from_str_radix(f.get(i)?, 16).ok();
            const HAS_GATEWAY: u32 = 2;
            let is_default = hex(1)? == 0 && hex(7)? == 0 && hex(3)? & HAS_GATEWAY != 0;
            // Little-endian on every machine this runs on.
            is_default.then_some((
                f.get(6)?.parse::<u32>().ok()?,
                Ipv4Addr::from(hex(2)?.to_le_bytes()),
            ))
        })
        .min()
        .map(|(_, ip)| ip)
}

pub fn run() -> Result<()> {
    println!("Waiting for the phone. USB tethering must be on.");
    let mut phone = None;
    process::wait_until(
        Duration::from_secs(30),
        Duration::from_secs(1),
        &CancelToken::new(),
        || {
            phone = std::fs::read_to_string("/proc/net/route")
                .ok()
                .and_then(|t| gateway(&t));
            phone.is_some()
        },
    );
    let phone = phone.ok_or_else(|| {
        Error::NotReady("no phone found. Turn on USB tethering in the phone's settings.".into())
    })?;
    println!("Connecting to {phone}. Press F8 for the viewer's menu.");
    let status = std::process::Command::new("vncviewer")
        .arg(format!("{phone}::5901"))
        .args(VIEWER_OPTIONS)
        .status()
        .context("start vncviewer (package tigervnc-viewer)")?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::other(format!(
            "vncviewer ended with {}",
            process::describe(status)
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_phone_among_routes() {
        let table =
            "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
            wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
            usb0\t00000000\t812AA8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
            usb0\t002AA8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n";
        assert_eq!(gateway(table), Some(Ipv4Addr::new(192, 168, 42, 129)));
        assert_eq!(gateway("Iface\n"), None);
        assert_eq!(gateway("Iface\ngarbage 1 2\n"), None);
    }
}
