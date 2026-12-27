# DroidDesk 3.0.0: final verification

26 December 2026, branch `release/3.0`.

**Not ready for release. DroidDesk 3.0 has never run on a phone.** No phone was available. How each result was
reached is in [TESTING.md](TESTING.md).

## Where `libXlorie.so` comes from

| | |
|---|---|
| Source | <https://github.com/termux/termux-x11>, commit `455aeee72caa1f81aef74dffe158b0b68179ae6e`, 7 July 2026 |
| Build | Everything points to the GitHub Actions of the same repository, `.github/workflows/debug_build.yml` |
| Change for DroidDesk | One text in the finished file, `/data/data/com.termux/files/usr/tmp`. DroidDesk's own history holds the file before and after |
| Not proven | The original download is gone and could not be compared. No byte-for-byte rebuild without NDK r28c |

The earlier report assumed an unpublished copy of the repository. **That was wrong.** Evidence:
[vendor/libXlorie/README.md](../vendor/libXlorie/README.md).

## Licenses and source

| Part | Source, license text, notices | Source gives the shipped file |
|---|---|---|
| DroidDesk, GPL-3.0; Rust libraries | Complete | Yes, identical, built without internet |
| PRoot, GPL-2.0-or-later, and talloc, LGPL-3.0-or-later | Complete, in the repository | Yes, identical |
| Mesa's Turnip driver, MIT and others | Complete | Yes, identical |
| `libXlorie.so`, GPL-3.0, with 16 libraries | Complete, commits checked | **Not identical**: same functions and texts, other compiler |

All byte-for-byte comparisons were made on one computer. GitHub Actions builds the APK with the NDK; its files were
not compared. The Git history holds the old Termux bootstrap without its source, see [COMPLIANCE.md](../COMPLIANCE.md). This is no legal advice, and nobody with legal training has looked at it.
**Do not pass on the test APK without both source archives.**

## Defects

| Defect | State |
|---|---|
| A tap on the dock right after the loading screen was lost | **Fixed.** Before 8 of 8 lost, now 0 of 10; under load 0 of 5. The start takes about 2 seconds longer on a PC |
| A restore cut off while it exchanged the folders left the home folder empty until the next start of the desktop | **Fixed.** No file was lost before either |
| Panels late on a very slow device | Open. In the 20 to 50 times slower ARM64 machine LXQt's panel came 7 s and KDE's 165 s after the loading screen. Every start and every restart brought them. On the PC all four were there at once |
| MATE does not bring back a panel that crashed | Open. A restart does |
| Nepali shows as boxes until a font is installed | Open. `fonts-lohit-deva` from Apps works on ARM64; letters join. XFCE's terminal does not join them |

## Tests

| Where | What | Result |
|---|---|---|
| PC | 187 tests, lints, format, 265 libraries against known weaknesses, 333 Android names for API 28 and 37 | All passed |
| PC, real Ubuntu | Killed installations, updates and restores with a user's files compared each time | No file lost or changed |
| PC | Test APK built twice and once without internet | 11 of 11 files identical |
| PC | Package, version, ARM64 only, signature v2, permissions; no `su`, Magisk, SuperSU or mandatory Termux | As intended |
| ARM64 machine with Android 9's C library and system call filter | The four desktops with the real `libXlorie.so` and the APK's PRoot, start and restart | Passed, late panels as above |
| **Phone** | [DEVICE_TEST_PLAN.md](DEVICE_TEST_PLAN.md) | **Nothing tested** |

Test APK `DroidDesk-3.0.0-test.apk`, development key. Its SHA-256 is in `SHA256SUMS`, handed over with it.
It is for tests on phones without a DroidDesk, and no release.

Also untested: SELinux, graphics chips and the Adreno driver, AAudio, the signature of Ubuntu's image server,
Firefox, VS Code, an update over 1.3.1.

## What blocks the release

1. The device test plan, passed on an unrooted ARM64 phone with Android 9 and one with Android 10. 01 to 05 first
2. The release key of 1.3.1, and an update over 1.3.1 with it (DEV-50 to DEV-52)
3. A decision on `libXlorie.so`: ship it with the doubt above, or rebuild it with NDK r28c
4. Both source archives published beside the APK

Users who run an older DroidDesk with root must make a snapshot there **before** they update.
