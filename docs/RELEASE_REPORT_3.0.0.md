# DroidDesk 3.0.0: validation report

26 December 2026, branch `release/3.0`.

**Not ready for release. DroidDesk 3.0 has never run on a phone.** No phone was available, so every phone test is
BLOCKED. How each result was reached is in [TESTING.md](TESTING.md).

## Verified

On a PC with real Ubuntu packages, or on an ARM64 kernel with Android 9's C library and system call
filter, always as an ordinary user without rights:

- No root: no code, file or permission for it in the APK
- From "nothing installed" to a used XFCE, on both; interruptions, damage and lack of space on the PC
- XFCE, LXQt, MATE, KDE on both: panel, file manager, terminal, stop with nothing left
- Real PRoot from the APK
- **Real `libXlorie.so` from the APK, outside Android**: 230 starts, windows, touch, mouse, keys, text and
  clipboard with नेपाली, sizes and turning, losing the surface and the connection and coming back
- 191 updates with interruptions, repair and going back; Git, Python, Node.js, GCC, Clang, Rust
- Snapshots, and data in the shape of 1.3.1
- 187 tests, 0 failed; lints clean; 265 libraries without a known weakness
- APK: package, version, ARM64 only, alignment, signature v2 with the development key
- The APK can be built without internet from the two source archives

## Partially verified

| Part | What is proven | What is missing |
|---|---|---|
| Installation by tapping | The app's screens in a simulation; the work behind them for real | One tap on a phone |
| Signature of Ubuntu's image | The key is Ubuntu's; a real signature of the same kind is accepted; file names fit | The image server's own signature |
| Display | The library fills the right buffer | Android's surface and graphics chip |
| Sound, microphone | Up to the last step inside the app | AAudio, a loudspeaker |
| Background and recovery | App killed, X server killed, connection lost | Android's own limits |
| All packages of LXQt, MATE, KDE | Installed on the PC through the app | On ARM64 they were installed beforehand |

## Not tested

Anything on a phone: start, SELinux, permissions, real speed, battery, notifications, TalkBack. The Adreno
driver, which is off by default and marked experimental. Firefox and VS Code. Update over 1.3.1.

## Defects

| Defect | State |
|---|---|
| Black screen after a slow start: the X server dropped a desktop that was just connecting | **Fixed**, proven with the real library: 40 fresh starts of the server in 40 connections before, none after |
| Turned below a large window, the dock was left in the middle of the screen | **Fixed**, checked with the real library |
| Notices for 25 X.Org texts and Mesa's BSD and Apache parts were missing | **Fixed** |
| A tap on the dock is lost while the dock still loads | Open, XFCE's behaviour. Tap again |
| The dock hides below a large window | Intended. It comes back at the lower edge |
| Nepali and some other scripts show as boxes in Ubuntu at first | Open. Install `fonts-lohit-deva` from Apps |
| On an overloaded device a desktop may start without its panel | Open. Restart the desktop |

The file manager's window was visible in every run once it was opened after the dock had loaded.

## Licenses

| Part | Result |
|---|---|
| `libXlorie.so`, GPL-3.0 | All 17 source repositories found, commits checked. Built from them: same functions and texts, runs a desktop. **Open:** which repository made the bundled file |
| Mesa, MIT, BSD, Apache-2.0 | Source with checksum, notices complete |
| PRoot, GPL-2.0-or-later | Source, change and text in the repository, compiled with each build |
| talloc, LGPL-3.0-or-later | Source and texts in the repository; can be exchanged and rebuilt |
| Rust libraries | Texts in the app; source in the archive |

`cargo xtask sources` makes the archive. This is no legal advice.

**The test APK is for the owner's own tests. Do not pass it on without both source archives.**

## What blocks the release

1. [DEVICE_TEST_PLAN.md](DEVICE_TEST_PLAN.md) on a phone with Android 9 and one with Android 10
2. The release key of 1.3.1, and an update over 1.3.1 with it (DEV-50 to DEV-52)
3. The owner's word on where `libXlorie.so` was built
4. Both source archives published beside the APK

Users who run an older DroidDesk with root must make a snapshot there **before** they update.
