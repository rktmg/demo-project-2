# Testing

```sh
cargo test --workspace
cargo clippy --workspace --all-targets --all-features
cargo fmt --all --check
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

## Rooted safety tests

`crates/runtime/tests/chroot_safety.rs` tries what must never lose data: setup over an existing
system, snapshots, Stop and Cancel during package work, a power loss, the end of the app. Prepare the
folder `E` as described below, with an installed Xfce, and run
`cargo test -p droiddesk-runtime --test chroot_safety -- --ignored --test-threads=1`.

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

## Results for 2.1.1

Checked on 25 December 2026 on Ubuntu 24.04, x86-64. The full list with evidence is in
[RELEASE_AUDIT_2.1.0.md](RELEASE_AUDIT_2.1.0.md).

| Check | Result |
|---|---|
| `cargo test --workspace` | 229 passed, 8 need root or files |
| `cargo fmt --check`; Clippy for PC, Android, both shims | Clean |
| `cargo audit` | No known weakness |
| Rooted safety tests, x86-64 | 6 of 6 |
| Rooted life cycle, x86-64: XFCE, LXQt, MATE, KDE | Passed |
| Rooted life cycle, **ARM64, Android 9 C library**: XFCE | Passed, with 63 real updates |
| Non-root life cycle, **ARM64, Android 9 C library**: all four | Passed, with stand-ins for the desktop programs |
| 326 Android names against API 28 and 37 | All exist or are behind a version check |
| App layer inside a Java virtual machine with stand-ins | Screens, foreign intents, update answer worked |
| Test APK: `aapt`, `zipalign`, `apksigner` | Accepted; signature scheme v2, development key |

The Java test harness is not part of the repository, because it is Java code.

## Not tested

- Anything on a phone, including start-up, permissions, background limits and SELinux
- The real `libXlorie.so`, any GPU, any sound, TalkBack
- Real desktop programs from Termux's repositories
- The setup from Ubuntu's own server with its real signature, the Kali image, Android's update installer

## Device checklist

The tests for phones, with a place for their results, are in
[DEVICE_TEST_RESULTS.md](DEVICE_TEST_RESULTS.md). What a release needs is in
[RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md).

`adb logcat -s DroidDesk LorieNative` shows what the app does.
