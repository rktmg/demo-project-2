# Testing

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
```

The tests run on a Linux PC without a phone or root. Some skip themselves when a tool is missing:
`Xvfb` for the X11 query, OpenGL ES (`libegl1`, `libgles2`, Mesa) for drawing.

## What the tests cover

| Area | How |
|---|---|
| Settings, names, checksums, archives, paths | Unit tests, including hostile input: `../`, symbolic links, oversized entries |
| Processes | Real programs: output, cancelling, time limits, orphaned children |
| Bootstrap | The real archive is unpacked and relocated |
| `hook` | Loaded into real programs with `LD_PRELOAD` |
| Interface | `crates/ui/tests/screens.rs` taps on what is visible, as a person would, and checks the result |
| Text | `text.rs` draws with Android 9's font list and samples of its fonts: joined letters, vowel signs, CJK and its national forms |
| Screen readers | `screen_reader.rs` checks on every screen that each control has a name, a role and a place, and uses the app through them |
| Packaging | Structure of DEX, manifest, resources, ZIP and signature |
| Compliance | Checksums of the bundled files and the source of every bootstrap package are documented |
| Termux command | The real program with recorded stand-ins for `apt-get`, `proot-distro` and others |

Screenshots of all screens:

```sh
EGL_PLATFORM=surfaceless DROIDDESK_SHOTS=/tmp/shots cargo test -p droiddesk-ui
```

## Android names

The compiler cannot check the names of Java methods. This compares each one, including those used by
the accessibility library, with a version of Android and demands a version check for newer ones:

```sh
cargo xtask api $ANDROID_HOME/platforms/android-28/android.jar
```

## Rooted life cycle

`crates/runtime/tests/chroot_e2e.rs` runs setup, updates, session, launchers, store, terminal,
snapshots and stop against a real Ubuntu. Use a virtual machine that you can discard: it needs a `su`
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
   This skips the download. The first setup of a phone is a different case, without any folder in
   `E/app/files`; `crates/runtime/tests/first_setup.rs` covers what is special about it.
6. Start `Xvfb :0 -screen 0 720x1600x24 -ac` and bind `/tmp/.X11-unix` to
   `E/app/files/tmp/.X11-unix`.
7. As the unprivileged user, with `E/bin` first in `PATH`:
   `DROIDDESK_E2E=E cargo test -p droiddesk-runtime --test chroot_e2e -- --ignored --nocapture`

`DROIDDESK_DESKTOP=lxqt`, `mate` or `kde` chooses another desktop.
`DROIDDESK_SCREENSHOT=COMMAND` runs a command while the file manager is open.

## Non-root life cycle, and Android 9 on a PC

`crates/runtime/tests/native_e2e.rs` is an ARM64 Android program. It installs the real bootstrap,
serves a small package repository to it and goes through setup, session, store, updates and removal
with all four desktops. The packages contain stand-ins for the desktop programs. It works on a phone,
from a folder that may contain programs, or on a PC in a folder with Android's C library:

1. Create a root folder `R` with `system/bin/linker64`, `system/lib64/libc.so`, `libm.so`, `libdl.so`,
   `libc++.so`, `liblog.so` and an ARM64 `system/bin/sh`, from an image of the Android version to test.
2. Register QEMU for ARM64 programs with the flags `OCF`
   (`/proc/sys/fs/binfmt_misc/register`).
3. Build: `cargo test --release --target aarch64-linux-android -p droiddesk-runtime --test native_e2e --no-run`
4. Copy the program to `R/data/data/com.orailnoor.droiddesk/native_e2e`, the libraries from an APK to
   `lib` beside it, and the files of `assets` to `assets`.
5. In its own PID namespace, with `/proc` and `/dev` mounted, as an unprivileged user:
   `chroot R /data/data/com.orailnoor.droiddesk/native_e2e`, with that folder in `DROIDDESK_NATIVE_E2E`.

`chroot_e2e` can be built and run the same way with an ARM64 Ubuntu. Set `DROIDDESK_SLOW=6` then: it
extends the time limits and skips looking into a running session, because QEMU's threads keep a
program from joining a mount namespace.

## Results for 2.1.0

Checked on 25 December 2026 on Ubuntu 24.04, x86-64.

| Check | Result |
|---|---|
| `cargo test --workspace` | 184 passed |
| Clippy, PC and Android builds | No warnings |
| Rooted life cycle, x86-64: XFCE, LXQt, MATE, KDE | Passed; no process and no mount left afterwards |
| Rooted life cycle, **ARM64, Android 9 userspace**: XFCE | Passed, with 63 real updates |
| Non-root life cycle, **ARM64, Android 9 userspace**: all four | Passed |
| System calls of the non-root life cycle against Android 9's filter | None forbidden |
| Turning the screen with each desktop | Panels, background and maximized windows follow |
| 324 Android names against API 28 and 30 to 37 | All exist or are behind a version check |
| App layer inside a Java virtual machine with stand-ins for Android 9 and libXlorie, `-Xcheck:jni` | Activities, services, input, clipboard, rotation, loss of the window and of the X server worked, with a real XFCE session behind them |
| The same with a simulated screen reader | Explored by touch, moved the focus, pressed buttons, scrolled, opened the keyboard in a text field |
| Processor time of the drawing threads during 5 idle seconds | 0 |
| APK: `aapt`, `zipalign`, `apksigner` | Accepted; signature scheme v2 |
| `classes.dex`: `dexdump`, and loaded as Java with full verification | All 11 classes accepted |
| Libraries: undefined symbols compared with Android 9's lists | None missing |
| Alignment for 16 KB pages | All libraries |

The Java test harness is not part of the repository, because it is Java code.

## Not tested

- Anything on a phone, including start-up, permissions, background limits and SELinux
- The real `libXlorie.so`, any GPU, any sound, TalkBack
- Real desktop programs from Termux's repositories
- HTTPS downloads of root file systems, the Kali image, the update installer

## Device checklist

Before a release, on one rooted and one non-rooted ARM64 phone, once with Android 9 or 10 and
once with Android 15 or later:

1. Install over version 1.3.1 signed with the release key. The desktop must still be there, with the
   user's own settings.
2. Fresh setup. Cancel it once in the middle, then finish it.
3. Open the desktop. Try the three input modes, the keyboard, copy and paste in both
   directions, rotation, and a USB or Bluetooth mouse.
4. Install Firefox and a text editor from the store. Without root, play a video with sound.
5. Change the desktop environment in Settings and back.
6. Set the phone to Nepali, Japanese and Chinese and look at app names.
7. Turn TalkBack on and set up, start and stop the desktop without looking.
8. Leave the app for an hour with the screen off and return.
9. Stop from the notification. `ps` must show no Linux process.
10. Create a snapshot, change a file, restore.
11. Compare `adb shell dumpsys batterystats` with the desktop idle.

`adb logcat -s DroidDesk LorieNative` shows what the app does.
