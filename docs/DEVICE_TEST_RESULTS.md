# Device test results

**No test has run on a phone.** No device, Android emulator or hardware virtualisation was available.
This file holds the tests that need one, so that whoever has a phone can fill in the results. Results
of simulations are in [TESTING.md](TESTING.md) and do not count here.

Status is PASS, FAIL, PARTIAL, BLOCKED or NOT TESTED. Everything below is BLOCKED for the same reason,
so the column "Actual" is empty.

## Before you begin

1. Use a phone whose data you can lose, or make a full backup. **Do not uninstall an existing
   DroidDesk: Android deletes its Linux system.**
2. A build with the development key cannot be installed over a published version. That is no fault.
   Use a phone without DroidDesk for it.
3. For each test, write down phone and Android version, and keep the output of
   `adb logcat -s DroidDesk LorieNative`.

At least two ARM64 phones without root are needed, one with Android 9 or 10 and one with Android 15 or
later. One of them should have a Snapdragon processor.

## Every phone

| ID | Test | Procedure | Expected | Actual | Status |
|---|---|---|---|---|---|
| DEV-01 | Installation and first start | `adb install`, open | Welcome screen, no crash | | BLOCKED |
| DEV-02 | **Installation from Ubuntu's own server** | "Install Ubuntu" with XFCE over Wi-Fi | The signature is accepted, it finishes; "Start desktop" shows it. Write down the time | | BLOCKED |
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
| DEV-16 | Really without root | `adb shell ps -A -o USER,NAME` while the desktop runs | All of the app's user | | BLOCKED |
| DEV-17 | Programs may be started | Android 10 and later forbid it for newer apps; DroidDesk targets API 28 | Programs run | | BLOCKED |
| DEV-18 | SELinux and system call filter | `logcat` for `avc: denied` and `SIGSYS` during all of these | Nothing that breaks a function | | BLOCKED |
| DEV-19 | App ends while the desktop runs | Swipe it away, open again | Desktop is found, documents still open | | BLOCKED |
| DEV-20 | Force stop during the installation | Settings, Force stop; open again | "Continue installation" finishes | | BLOCKED |
| DEV-21 | Power loss during an update | Hold the power key while it unpacks | "An installation was interrupted", Repair works | | BLOCKED |
| DEV-22 | Airplane mode during the installation, then off | Try again | A clear message; continues | | BLOCKED |
| DEV-23 | LXQt, MATE, KDE | Change the desktop, open terminal and file manager | Works | | BLOCKED |
| DEV-24 | Android 12 and later limits child processes | KDE with several programs | Nothing disappears, or it is known what does | | BLOCKED |
| DEV-25 | Sound | A video in Firefox; headphones in and out | Sound without gaps, in time with the picture | | BLOCKED |
| DEV-26 | Microphone | Turn it on, record with `parecord` | Android asks once; Android's indicator shows only while it records | | BLOCKED |
| DEV-27 | Graphics acceleration, Snapdragon only | Turn it on, restart the desktop, `glxinfo -B` | Names Adreno, or stays off with a message | | BLOCKED |
| DEV-28 | Snapshot and restore | Compare permissions of `.ssh` and a file with an unusual name | All the same | | BLOCKED |
| DEV-29 | Node.js, GCC, Python, Rust | From the store; run a project | Works | | BLOCKED |
| DEV-30 | Firefox and VS Code | From the store | Install and open | | BLOCKED |
| DEV-31 | Phone with 16 KB memory pages | Any of these | Starts | | BLOCKED |

## Upgrade, needs the release key

| ID | Test | Procedure | Expected | Actual | Status |
|---|---|---|---|---|---|
| DEV-50 | 1.3.1 to this version, with root | Installed published APK with own files; list them with checksums before and after | Same files; "From an earlier DroidDesk" copies them | | BLOCKED |
| DEV-51 | 1.3.1 or 2.x without root | As above | Same files; copied; deleted only on request | | BLOCKED |
| DEV-52 | Snapshot of 2.1.1 with root | Restore it | Files in the home folder | | BLOCKED |

## Step by step, phones A and B

The numbers of [DEVICE_TEST_PLAN.md](DEVICE_TEST_PLAN.md). Enter PASS or FAIL with the folder of the evidence.

| No. | Android 9 (A09) | Android 10 (A10) |
|---|---|---|
| 01 to 09, beginner | NOT TESTED | NOT TESTED |
| 10 to 15, Android | NOT TESTED | NOT TESTED |
| 20 to 30, use | NOT TESTED | NOT TESTED |
| 40 to 48, recovery | NOT TESTED | NOT TESTED |
| 60 to 67, sound, graphics, other desktops | NOT TESTED | NOT TESTED |
