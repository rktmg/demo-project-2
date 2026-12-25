// SPDX-License-Identifier: GPL-3.0-only
//! What the rooted tests share: a pretend phone around a real Linux system.
#![allow(dead_code)]
use droiddesk_core::text::shell_quote;
use droiddesk_core::{AppPaths, Error, IoContext, Result};
use droiddesk_linux::launchers::AndroidApp;
use droiddesk_runtime::platform::ReadSeek;
use droiddesk_runtime::{http::Http, DeviceInfo, Engine, Model, Platform};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct HostPlatform {
    pub base: PathBuf,
    pub launched: Arc<Mutex<Vec<String>>>,
}

impl Platform for HostPlatform {
    fn paths(&self) -> AppPaths {
        AppPaths::new(
            self.base.join("app/files"),
            self.base.join("app/cache"),
            self.base.join("lib"),
        )
    }
    fn dev(&self) -> PathBuf {
        "/nonexistent".into()
    }
    fn asset(&self, name: &str) -> Result<Box<dyn ReadSeek>> {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets")
            .join(name);
        Ok(Box::new(
            std::fs::File::open(&file).context(format!("open {}", file.display()))?,
        ))
    }
    fn version(&self) -> String {
        "99.0.0".into()
    }
    fn device(&self) -> DeviceInfo {
        DeviceInfo::default()
    }
    fn android_apps(&self) -> Vec<AndroidApp> {
        vec![AndroidApp {
            package: "com.android.chrome".into(),
            label: "Chrome".into(),
        }]
    }
    fn app_icon_png(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn launch_app(&self, package: &str) -> Result<()> {
        self.launched.lock().unwrap().push(package.into());
        Ok(())
    }
    fn open_setting(&self, id: &str) {
        self.launched.lock().unwrap().push(format!("setting:{id}"));
    }
    fn open_url(&self, _: &str) {}
    fn keep_alive(&self, _: bool) {}
    fn show_desktop(&self) {}
    fn close_desktop(&self) {}
    fn stop_x_server(&self) {}
    fn verify_update(&self, _: &Path) -> Result<()> {
        Err(Error::other("not on Android"))
    }
    fn install_update(&self, _: &Path) -> Result<()> {
        Err(Error::other("not on Android"))
    }
    fn battery_unrestricted(&self) -> bool {
        true
    }
    fn request_battery_exemption(&self) {}
    fn is_home_app(&self) -> bool {
        false
    }
    fn request_home_role(&self) {}
    fn choose_other_home(&self) {}
    fn repaint(&self) {}
}

/// `DROIDDESK_SLOW` multiplies every time limit, for emulated processors.
pub fn slow() -> u64 {
    std::env::var("DROIDDESK_SLOW")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
}

pub fn emulated() -> bool {
    slow() > 1
}

pub fn wait(engine: &Engine, what: &str, secs: u64, mut done: impl FnMut(&Model) -> bool) {
    let start = Instant::now();
    let mut shown = String::new();
    loop {
        {
            let m = engine.model();
            if done(&m) {
                println!("[{:>5.1}s] {what}", start.elapsed().as_secs_f32());
                return;
            }
            let status = m
                .setup
                .as_ref()
                .map(|t| t.status.clone())
                .or(m.package_task.as_ref().map(|p| p.task.status.clone()));
            if let Some(s) = status.filter(|s| *s != shown) {
                println!("[{:>5.1}s]   {s}", start.elapsed().as_secs_f32());
                shown = s;
            }
            if let Some(e) = &m.setup_error {
                panic!(
                    "{e}\n{}",
                    m.setup
                        .as_ref()
                        .map(|t| t.log.as_str().to_owned())
                        .unwrap_or_default()
                );
            }
            assert!(
                start.elapsed().as_secs() < secs * slow(),
                "timed out: {what}; notice {:?}; terminal {:?}",
                m.notice,
                droiddesk_core::text::tail(m.terminal.log.as_str(), 600)
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn inside(base: &Path, script: &str) -> String {
    let files = base.join("app/files");
    let helper = base.join("lib/libdroiddesk_helper.so");
    let line = format!(
        "{} root {} {} exec bash -c {}",
        helper.display(),
        files.display(),
        base.join("lib").display(),
        shell_quote(script)
    );
    let out = std::process::Command::new("su")
        .args(["-c", &line])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Folder prepared as described in `docs/TESTING.md`, and an engine that found its `su`.
pub fn start() -> (PathBuf, Engine, Arc<Mutex<Vec<String>>>) {
    let base = PathBuf::from(std::env::var("DROIDDESK_E2E").expect("DROIDDESK_E2E"));
    assert_ne!(
        droiddesk_security::own_uid(),
        0,
        "the app never runs as root; neither should this test"
    );
    let launched = Arc::new(Mutex::new(vec![]));
    let engine = Engine::new(
        Arc::new(HostPlatform {
            base: base.clone(),
            launched: launched.clone(),
        }),
        Http::new(),
    );
    engine.launch(false);
    wait(&engine, "root probed", 20, |m| m.root == Some(true));
    (base, engine, launched)
}
