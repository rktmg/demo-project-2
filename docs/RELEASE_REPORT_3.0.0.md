# DroidDesk 3.0.0: report

25 December 2026, branch `release/3.0`.

**3.0.0 is not complete and not ready for release. It has never run on a phone.** Everything that can be
done without one is done. No phone was available, so every phone test is BLOCKED.

The steps behind each result are in [TESTING.md](TESTING.md).

## What changed

- Ubuntu 24.04 in PRoot is the only way DroidDesk runs. Root, chroot, `su`, Kali and the Termux
  runtime are out of the source, not only out of the screens.
- "Install Ubuntu" downloads, checks and sets up everything with one tap. It can be cancelled and
  continues where it stopped.
- DroidDesk's own logic is Rust. Not Rust, and named as such: PRoot, talloc and Mesa in C and C++, the X
  server `libXlorie.so`, a 2 KB assembly launcher, a small generated DEX that hands Android's calls
  to Rust, shell scripts inside Ubuntu, and all of Ubuntu.

## Status by area

| Area | Verified | Partially verified | Not tested |
|---|---|---|---|
| No root | No root code, permission or file in the APK; all tests as user 10123 without capabilities | Android 9's system call filter and C library, on an ARM64 kernel | SELinux on a phone |
| Installation | Real Ubuntu packages, x86-64; interrupted, damaged and without space | From nothing to a used XFCE on an ARM64 kernel with Android 9's C library; image signed with a test key | Ubuntu's own image server and signature |
| Desktops | XFCE, LXQt, MATE, KDE used on x86-64 | XFCE used on ARM64 | The other three on ARM64; any on a phone |
| Display and input | Turning, clipboard, keyboard between X programs | Touch, pen, app side of clipboard: simulation | The real `libXlorie.so` |
| Graphics | Software OpenGL, GLES, Vulkan; Zink on software Vulkan | | Adreno driver, off by default and marked experimental |
| Sound | Loudspeaker and microphone up to the app's end of the pipe | | AAudio |
| Packages, developer tools | Git, Python, GCC, Clang, Rust, Node.js, npm; 191 updates with interruptions, repair, going back | Git, Python, htop on ARM64 | Firefox and VS Code: their servers were not reachable |
| Data and migration | Snapshots, kept homes, data of 1.3.1's shape, snapshots made by 2.1.1 | | Update over the published 1.3.1 on a phone |
| Security | Review, 265 dependencies without a known weakness | | |
| Code | 187 tests passed, 0 failed; lints clean; build repeats exactly | | |

## Found in the last round

| Finding | Result |
|---|---|
| The X server could drop a desktop that was just starting, leaving a black screen | Fixed: started with `-noreset`. Seen with a stand-in server, to be confirmed on a phone |
| On Android 9, `stat -c %F` called every file empty | Fixed in PRoot, checked on ARM64 |
| `npm install` failed when several threads used links | Fixed in PRoot; 6 of 6 installations of express work |
| A tap on XFCE's dock is lost while the dock still loads | XFCE's behaviour, not changed. Seconds on a loaded PC |

## What blocks a release

1. **Phone tests**: DEV-01 to DEV-31 and DEV-50 to DEV-52 in
   [DEVICE_TEST_RESULTS.md](DEVICE_TEST_RESULTS.md), with at least one phone on Android 9 or 10.
   DEV-02 comes first: it shows whether Android starts PRoot and whether Ubuntu's real signature is
   accepted.
2. **The release key of 1.3.1.** None was created or replaced. The test APK carries a development key and
   cannot be installed over a published DroidDesk.
3. **Sources of `libXlorie.so` and Mesa** beside the APK, see [COMPLIANCE.md](../COMPLIANCE.md).

Users who run DroidDesk 1.3.1 or 2.x with root must make a snapshot in the old version **before** they
update. Files that belong to root cannot be read without it. DroidDesk 3.0 leaves them untouched and says so.
