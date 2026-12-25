// SPDX-License-Identifier: GPL-3.0-only
//! What the application needs from Android. The real implementation lives in
//! `droiddesk-android`; tests and the desktop preview use their own.
use droiddesk_core::{AppPaths, Result};
use droiddesk_linux::launchers::AndroidApp;
use std::io::{Read, Seek};
use std::path::Path;

pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

#[derive(Clone, Debug, Default)]
pub struct DeviceInfo {
    pub model: String,
    pub android: String,
    pub abi: String,
    /// `ro.hardware.egl` or the EGL vendor.
    pub gpu: String,
    pub ram_mb: u64,
}

pub trait Platform: Send + Sync + 'static {
    fn paths(&self) -> AppPaths;
    /// Device directory, `/dev` outside of tests.
    fn dev(&self) -> std::path::PathBuf {
        "/dev".into()
    }
    /// A file packaged with the app.
    fn asset(&self, name: &str) -> Result<Box<dyn ReadSeek>>;
    fn version(&self) -> String;
    fn device(&self) -> DeviceInfo;
    /// Addresses of the name servers of the network in use.
    fn dns_servers(&self) -> Vec<String> {
        vec![]
    }
    /// Like "Asia/Kathmandu".
    fn time_zone(&self) -> Option<String> {
        None
    }

    /// Launchable Android apps other than DroidDesk, sorted by label.
    fn android_apps(&self) -> Vec<AndroidApp>;
    fn app_icon_png(&self, package: &str) -> Option<Vec<u8>>;
    fn launch_app(&self, package: &str) -> Result<()>;
    /// Opens a settings page: wifi, bluetooth, display, sound, hotspot, battery.
    fn open_setting(&self, id: &str);
    fn open_url(&self, url: &str);

    /// Starts or stops the foreground service and wake lock.
    fn keep_alive(&self, on: bool);
    fn show_desktop(&self);
    fn close_desktop(&self);
    fn stop_x_server(&self);

    /// Fails with a readable message when the APK is not a DroidDesk signed with our key.
    fn verify_update(&self, apk: &Path) -> Result<()>;
    /// Hands the APK to the system installer; may first open the permission page.
    fn install_update(&self, apk: &Path) -> Result<()>;

    /// Opens the loudspeaker for the format named in [`crate::audio`].
    fn speaker(&self) -> Result<Box<dyn crate::audio::Speaker>> {
        Err(droiddesk_core::Error::other("this device has no sound"))
    }
    /// Opens the microphone. Fails without the user's permission.
    fn microphone(&self) -> Result<Box<dyn crate::audio::Microphone>> {
        Err(droiddesk_core::Error::other(
            "this device has no microphone",
        ))
    }
    fn request_microphone(&self) {}

    fn battery_unrestricted(&self) -> bool;
    fn request_battery_exemption(&self);
    fn is_home_app(&self) -> bool;
    fn request_home_role(&self);
    fn choose_other_home(&self);

    /// Something in the model changed.
    fn repaint(&self);
}
