// SPDX-License-Identifier: GPL-3.0-only
//! Chooses how Ubuntu's programs draw, and produces the matching Mesa environment. Mesa itself is
//! an upstream package; nothing of it is reimplemented here.
//!
//! The graphics libraries of an Android phone cannot be loaded by Ubuntu's programs. Hardware is only
//! reachable on Adreno, through Mesa's Turnip driver with its KGSL backend and Zink on top. Ubuntu
//! builds Turnip without that backend, so it counts only if a suitable driver was put in place.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::Path;

pub type Env = BTreeMap<String, String>;

/// Description of the driver inside Ubuntu.
pub const DRIVER: &str = "/usr/local/share/droiddesk/turnip-kgsl.json";

/// The driver itself. Not in a folder where other programs look for libraries.
pub const LIBRARY: &str = "/usr/local/share/droiddesk/libvulkan_freedreno.so";
/// What the driver needs, and the tool that tries it.
pub const PACKAGES: &[&str] = &[
    "libgl1-mesa-dri",
    "libvulkan1",
    "vulkan-tools",
    "zlib1g",
    "libzstd1",
    "libexpat1",
    "libstdc++6",
    "libxcb1",
    "libx11-xcb1",
    "libxcb-xfixes0",
    "libxcb-randr0",
];

/// Tells Vulkan where the driver is.
pub fn description() -> String {
    format!("{{\"file_format_version\":\"1.0.0\",\"ICD\":{{\"library_path\":\"{LIBRARY}\",\"api_version\":\"1.3.0\"}}}}\n")
}

/// Reads the answer of `vulkaninfo --summary` with only this driver.
pub fn finds_adreno(summary: &str) -> bool {
    summary.lines().any(|l| {
        l.split_once('=')
            .is_some_and(|(k, v)| k.trim() == "deviceName" && v.contains("Adreno"))
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Renderer {
    TurnipZink,
    #[default]
    Llvmpipe,
}

impl Renderer {
    pub fn label(self) -> &'static str {
        match self {
            Self::TurnipZink => "Hardware (Turnip and Zink)",
            Self::Llvmpipe => "Software (llvmpipe)",
        }
    }
    pub fn is_hardware(self) -> bool {
        self == Self::TurnipZink
    }
}

/// Qualcomm exposes the Adreno render device through KGSL on Android.
pub fn has_adreno(dev: &Path) -> bool {
    dev.join("kgsl-3d0").exists()
}

/// Hardware rendering needs the device and its driver inside `ubuntu`.
pub fn renderer(dev: &Path, ubuntu: &Path) -> Renderer {
    let driver = ubuntu.join(DRIVER.trim_start_matches('/'));
    if has_adreno(dev) && driver.is_file() {
        Renderer::TurnipZink
    } else {
        Renderer::Llvmpipe
    }
}

pub fn env(renderer: Renderer) -> Env {
    let list: &[(&str, &str)] = match renderer {
        Renderer::TurnipZink => &[
            ("VK_ICD_FILENAMES", DRIVER),
            ("MESA_LOADER_DRIVER_OVERRIDE", "zink"),
            ("GALLIUM_DRIVER", "zink"),
            // The chip draws, and the picture reaches the X server through memory. The direct way
            // needs an interface that Android's kernels do not have.
            ("MESA_VK_WSI_DEBUG", "sw"),
        ],
        Renderer::Llvmpipe => &[
            ("LIBGL_ALWAYS_SOFTWARE", "true"),
            // "swrast" is the loader module, "llvmpipe" the Gallium driver inside it.
            ("MESA_LOADER_DRIVER_OVERRIDE", "swrast"),
            ("GALLIUM_DRIVER", "llvmpipe"),
        ],
    };
    list.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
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

    #[test]
    fn only_a_real_chip_counts() {
        assert!(finds_adreno(
            "GPU0:\n\tdeviceName         = Turnip Adreno (TM) 740\n"
        ));
        assert!(!finds_adreno("\tdeviceName = llvmpipe (LLVM 20)\n"));
        assert!(!finds_adreno("ERROR: no Adreno"));
        assert!(description().contains(LIBRARY));
    }

    #[test]
    fn hardware_needs_device_and_driver() {
        let d = tempfile::tempdir().unwrap();
        let (dev, ubuntu) = (d.path().join("dev"), d.path().join("ubuntu"));
        fs::create_dir(&dev).unwrap();
        assert_eq!(renderer(&dev, &ubuntu), Renderer::Llvmpipe);
        fs::write(dev.join("kgsl-3d0"), "").unwrap();
        assert_eq!(renderer(&dev, &ubuntu), Renderer::Llvmpipe);
        let driver = ubuntu.join(DRIVER.trim_start_matches('/'));
        fs::create_dir_all(driver.parent().unwrap()).unwrap();
        fs::write(driver, "{}").unwrap();
        assert_eq!(renderer(&dev, &ubuntu), Renderer::TurnipZink);
        assert_eq!(env(Renderer::TurnipZink)["GALLIUM_DRIVER"], "zink");
        assert!(!env(Renderer::TurnipZink).contains_key("LIBGL_ALWAYS_SOFTWARE"));
        assert!(!env(Renderer::Llvmpipe).contains_key("VK_ICD_FILENAMES"));
    }

    #[test]
    fn known_vendors() {
        assert_eq!(vendor_label("adreno"), "Adreno (Snapdragon)");
        assert_eq!(vendor_label(""), "Unknown GPU");
    }
}
