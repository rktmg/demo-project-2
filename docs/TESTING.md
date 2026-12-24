# Testing

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
```

The tests run on a Linux PC without a phone, network or root. Some skip themselves when a tool
is missing: `Xvfb` for the X11 query, OpenGL ES (`libegl1`, `libgles2`, Mesa) for drawing, Noto
fonts for Devanagari.

## What the tests cover

| Area | How |
|---|---|
| Settings, names, checksums, archives, paths | Unit tests, including hostile input: `../`, symbolic links, oversized entries |
| Processes | Real programs: output, cancelling, time limits, orphaned children |
| Bootstrap | The real archive is unpacked and relocated |
| `hook` | Loaded into real programs with `LD_PRELOAD` |
| Interface | `crates/ui/tests` taps on what is visible, as a person would, and checks the result |
| Packaging | Structure of DEX, manifest, resources, ZIP and signature |
| Termux command | The real program with recorded stand-ins for `apt-get`, `proot-distro` and others |

Screenshots of all screens:

```sh
EGL_PLATFORM=surfaceless DROIDDESK_SHOTS=/tmp/shots cargo test -p droiddesk-ui
```

## Rooted life cycle on a PC

`crates/runtime/tests/chroot_e2e.rs` runs setup, session, launchers, store, terminal, snapshots
and stop against a real Ubuntu. Use a virtual machine that you can discard: it needs a `su`
without a password.

1. Create a folder `E` with `app/files/tmp/.X11-unix`, `app/cache` and `bin`, owned by an
   unprivileged user.
2. Build for the PC: `cargo build --release -p droiddesk-helper -p droiddesk-hook`. Copy the
   results to `E/lib/libdroiddesk_helper.so` and `libdroiddesk_hook.so`. Build both `shim` crates
   for the PC's processor and copy them to `libdroiddesk_launch.so` and
   `libdroiddesk_close_range.so`.
3. Create a base system, `debootstrap noble base`, and pack it: `tar -C base -czf base.tar.gz .`
4. Put a program `E/bin/su` in place that accepts `-c COMMAND` and runs it as root.
5. Unpack: `E/lib/libdroiddesk_helper.so root E/app/files E/lib extract base.tar.gz`
6. Start `Xvfb :0 -screen 0 720x1600x24 -ac` and bind `/tmp/.X11-unix` to
   `E/app/files/tmp/.X11-unix`.
7. As the unprivileged user, with `E/bin` first in `PATH`:
   `DROIDDESK_E2E=E cargo test -p droiddesk-runtime --test chroot_e2e -- --ignored --nocapture`

## Results for 2.0.0

Checked on 25 December 2026 on Ubuntu 24.04, x86-64.

| Check | Result |
|---|---|
| `cargo test --workspace` | All passed |
| Clippy, PC and Android builds | No warnings |
| Rooted life cycle, Ubuntu 24.04 and XFCE | Passed; no process and no mount left afterwards |
| APK: `aapt`, `zipalign`, `apksigner` | Accepted; signature scheme v2 |
| `classes.dex`: `dexdump` | Accepted |
| Bytecode, translated to Java and loaded with full verification | All 10 classes accepted |
| Every JNI method name and signature, against the Android 6 API | All found. 13 names from newer versions were only reviewed by reading. |
| App layer inside a Java virtual machine with stand-ins for Android and libXlorie, `-Xcheck:jni` | Both activities, services, input, clipboard, rotation, loss of the window and of the X server worked, with a real XFCE session behind them |
| Processor time of the drawing threads during 5 idle seconds | 0 |
| Libraries: undefined symbols compared with Android 9's lists | None missing |
| Alignment for 16 KB pages | All libraries |

The Java test harness is not part of the repository, because it is Java code.

## Not tested

- Anything on a phone, including start-up, permissions and background limits
- The real `libXlorie.so`
- Termux's ARM64 programs, and therefore the whole non-root desktop
- Any GPU, sound, HTTPS downloads of root file systems, the update installer
- LXQt, MATE and KDE sessions, Kali

## Device checklist

Before a release, on one rooted and one non-rooted ARM64 phone, once with Android 9 or 10 and
once with Android 15 or later:

1. Install over version 1.3.1 signed with the release key. The desktop must still be there.
2. Fresh setup. Cancel it once in the middle, then finish it.
3. Open the desktop. Try the three input modes, the keyboard, copy and paste in both
   directions, rotation, and a USB or Bluetooth mouse.
4. Install Firefox and a text editor from the store. Play a video with sound.
5. Leave the app for an hour with the screen off and return.
6. Stop from the notification. `ps` must show no Linux process.
7. Create a snapshot, change a file, restore.
8. Compare `adb shell dumpsys batterystats` with the desktop idle.

`adb logcat -s DroidDesk LorieNative` shows what the app does.
