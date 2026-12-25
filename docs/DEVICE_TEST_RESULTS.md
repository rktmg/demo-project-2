# Device test results

**No test has run on a phone.** No device, Android emulator or hardware virtualisation was available.
This file holds the tests that need one, so that whoever has a phone can fill in the results. Results
of simulations are in [RELEASE_AUDIT_2.1.0.md](RELEASE_AUDIT_2.1.0.md) and do not count here.

Status is PASS, FAIL, PARTIAL, BLOCKED or NOT TESTED. Everything below is BLOCKED for the same reason,
so the column "Actual" is empty.

## Before you begin

1. Use a phone whose data you can lose, or make a full backup. **Do not uninstall an existing
   DroidDesk: Android deletes its Linux system.**
2. A build with the development key cannot be installed over a published version. That is no fault.
   Use a phone without DroidDesk for it.
3. For each test, write down phone, Android version, kind of root, and keep the output of
   `adb logcat -s DroidDesk LorieNative`.

At least two ARM64 phones are needed: one with root (Magisk or KernelSU), one without. One of them
should have Android 9 or 10, the other Android 15 or later.

## Both phones

| ID | Test | Procedure | Expected | Actual | Status |
|---|---|---|---|---|---|
| DEV-01 | Installation and first start | `adb install`, open | Welcome screen, no crash | | BLOCKED |
| DEV-02 | Setup from nothing | Install Linux with Xfce over Wi-Fi | Finishes; the desktop opens | | BLOCKED |
| DEV-03 | Setup is cancelled and continued | Cancel in the middle, start again | Continues, finishes | | BLOCKED |
| DEV-04 | Setup with the screen off | Lock the phone during the setup | Goes on; the notification shows progress | | BLOCKED |
| DEV-05 | Touch, trackpad mode, keyboard, mouse | Try each in a text editor | Works | | BLOCKED |
| DEV-06 | Rotation, split screen, scaling | Turn the phone with windows open | Panels and maximized windows follow | | BLOCKED |
| DEV-07 | Copy and paste, both directions | Text from an Android app to Linux and back | Same text | | BLOCKED |
| DEV-08 | Background for one hour, screen off | Return afterwards | The session is still there | | BLOCKED |
| DEV-09 | Stop from the notification | Then `ps -A` | No Linux program is left | | BLOCKED |
| DEV-10 | Restart of the phone | Open the app | Shows "Stopped"; the desktop starts | | BLOCKED |
| DEV-11 | Update inside the app | A newer build with the same key offered as a release | Android asks; data stays | | BLOCKED |
| DEV-12 | Intent from another app (B5) | `adb shell am start -n com.orailnoor.droiddesk/.MainActivity -a com.orailnoor.droiddesk.INSTALL_STATUS` with extras | Only opens the app | | BLOCKED |
| DEV-13 | TalkBack | Set up, start and stop without looking | Possible | | BLOCKED |
| DEV-14 | Languages | Nepali, Japanese, Chinese, Arabic | Names and joined letters are right | | BLOCKED |
| DEV-15 | Memory and battery | `dumpsys meminfo`, `dumpsys batterystats` with an idle desktop | No growth, little use | | BLOCKED |

## Phone with root

| ID | Test | Procedure | Expected | Actual | Status |
|---|---|---|---|---|---|
| DEV-20 | **First setup of Ubuntu from Ubuntu's own server (B8, m7)** | No DroidDesk on the phone before | The signature is accepted, setup finishes | | BLOCKED |
| DEV-21 | Root refused | Refuse in the superuser app, then allow | A clear message, "Ask for root again" works | | BLOCKED |
| DEV-22 | App ends while the desktop runs (M1) | `adb shell am kill` or swipe it away, open again | Desktop is found, documents still open | | BLOCKED |
| DEV-23 | Stop during an installation (B3) | Install GIMP, press Stop | GIMP is installed completely | | BLOCKED |
| DEV-24 | Cancel (M3) | Cancel during the download, then during unpacking | Stops at once; finishes and says so | | BLOCKED |
| DEV-25 | Power loss during an update (B4) | Hold the power key while it unpacks | "An installation was interrupted", Repair works | | BLOCKED |
| DEV-26 | Snapshot and restore (B2) | Compare permissions of `.ssh` and a file with an unusual name | All the same | | BLOCKED |
| DEV-27 | Update with airplane mode on (M2) | Update all | An error, not "up to date" | | BLOCKED |
| DEV-28 | Node.js | Install, run a project, remove, install again | Works; the project stays | | BLOCKED |
| DEV-29 | Kali | First setup | Finishes | | BLOCKED |
| DEV-30 | SELinux | `dmesg` and `logcat` for `avc: denied` during all of these | Nothing that breaks a function | | BLOCKED |
| DEV-31 | LXQt, MATE, KDE | Change the desktop, open terminal and file manager | Works | | BLOCKED |

## Phone without root

| ID | Test | Procedure | Expected | Actual | Status |
|---|---|---|---|---|---|
| DEV-40 | Setup from Termux's real servers | All four desktops | Finishes; the desktop opens | | BLOCKED |
| DEV-41 | Programs may be started | Android 10 and later forbid it for newer apps; DroidDesk targets API 28 | Programs run | | BLOCKED |
| DEV-42 | Android 12 and later limits child processes | Open many programs | Nothing disappears, or the app explains it | | BLOCKED |
| DEV-43 | Graphics and sound | `glxinfo`, a video in Firefox | Hardware graphics on Adreno, sound | | BLOCKED |
| DEV-44 | Node.js and npm | Install, run a project, remove, install again | Works | | BLOCKED |
| DEV-45 | Snapshot and restore | As DEV-26 | All the same | | BLOCKED |

## Upgrade, needs the release key

| ID | Test | Procedure | Expected | Actual | Status |
|---|---|---|---|---|---|
| DEV-50 | 1.3.1 to this version, with root | Installed published APK with own files; list them with checksums before and after | Same files | | BLOCKED |
| DEV-51 | 1.3.1 to this version, without root | As above | Same files | | BLOCKED |
| DEV-52 | Repair of system files (m8) | After DEV-50: Storage, Repair | `su` works for another user, home untouched | | BLOCKED |
| DEV-53 | 2.0.0 to this version | If a build with the release key exists | Same files | | BLOCKED |
