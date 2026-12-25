# Testing DroidDesk 3.0 on a phone

For whoever has a phone. Results go into [DEVICE_TEST_RESULTS.md](DEVICE_TEST_RESULTS.md); **no result has
been recorded yet**. A test counts only with its evidence.

## You need

| | |
|---|---|
| Phone A | **Android 9**, ARM64, not rooted, 3 GB of memory or more, 4 GB free. Decides whether 3.0 can be released |
| Phone B | **Android 10**, ARM64, not rooted. Android 10 is the first that stops newer apps from running programs of their own |
| Phone C, later | Android 15 or later, best with a Snapdragon processor |
| A computer | `adb`, a USB cable; "USB debugging" allowed on the phone |
| The APK | `DroidDesk-3.0.0-test.apk`; compare its SHA-256 with the report's |

**Protect existing data.** Do not uninstall a DroidDesk that is already on the phone: Android deletes its
Linux system with it. The test APK has a development key and cannot be installed over a published
DroidDesk. Use a phone without one.

`adb` is only for installing and for evidence. A user needs neither it, nor Termux, nor any command.

## After each test

```sh
scripts/device-report.sh A09-04
```

saves phone, processes with their rights, log, denied accesses and a picture. It only reads. Send the folder
for every FAIL.

IDs: `A09-` on phone A, `A10-` on phone B, with the same number.

## Part 1: as a beginner

In this order, on a phone that never had DroidDesk. **Stop at the first FAIL of 01 to 05**; the rest depends on them.

| No. | Do this | PASS only if |
|---|---|---|
| 01 | `adb logcat -G 16M`, `adb logcat -c`, `adb install DroidDesk-3.0.0-test.apk` | "Success" |
| 02 | Open DroidDesk from the app list | "Ubuntu on your phone" and "Install Ubuntu". No crash, no question for root |
| 03 | Wi-Fi on. Choose XFCE, tap **Install Ubuntu**, touch nothing | Progress moves; ends with "Installation complete". Write down minutes and MB. *This is the first use of Ubuntu's real server and signature. On "signature does not match", stop and report* |
| 04 | Tap **Start desktop** | Loading screen, then wallpaper and dock. Write down the seconds. If the dock comes later than the wallpaper, write down when. Black for more than 60 s is a FAIL; run the report script while it is black |
| 05 | Tap the folder in the dock | The file manager opens and shows files |
| 06 | Close it. Tap the terminal in the dock, type `uname -m; cat /etc/os-release`, Enter | `aarch64`, Ubuntu 24.04 |
| 07 | Go back to the app: **Stop** | "Desktop is off" within 30 s; the script lists no `proot` |
| 08 | **Start desktop** again; then **Restart** | Both show the desktop |
| 09 | 04 and 07 ten times in a row | Ten desktops, no black screen. Write down each time |

## Part 2: Android itself

| No. | What | Do this | PASS only if |
|---|---|---|---|
| 10 | User without root | Script while the desktop runs, `processes.txt` | Every line has the app's user, `CapEff: 0000000000000000`; no `su` |
| 11 | Sandbox | Same file; `problems.txt` | `Seccomp: 2` on every line; no `avc: denied` or `SIGSYS` that belongs to something that failed |
| 12 | Real PRoot | In the terminal: `grep TracerPid /proc/self/status; ln /etc/hostname h; stat -c "%h %s %F" h; rm h; dpkg --audit` | TracerPid is not 0; `2`, a size above 0, `regular file`; no output of `dpkg` |
| 13 | Running programs, phone B above all | Test 06 on Android 10 | No "Permission denied" for programs of Ubuntu |
| 14 | Real `libXlorie.so` | `logcat-app.txt` | "X server started", "Sent shared buffer", no "Failed", no endless "not of expected size" |
| 15 | Drawing | Drag a window for 10 s | No stripes, no wrong colours, no stale picture. The log names frames per second |

## Part 3: use

| No. | What | Do this | PASS only if |
|---|---|---|---|
| 20 | Touch | Direct mode: tap, long press, drag, two fingers to scroll, pinch | Each does what it says; the pointer is under the finger |
| 21 | Trackpad mode | Move, tap, two-finger tap, drag | As on a laptop |
| 22 | Keyboard on the screen | Text with capitals, digits, `| ~ { }`, Backspace held, Enter; Ctrl+C and Tab of the extra keys | Every character once, in order |
| 23 | Other scripts | Install `fonts-lohit-deva` from Apps, restart the desktop, type नेपाली into the file manager's search | Right, joined letters. Without the font they show as boxes; that is a known limit |
| 24 | Real keyboard and mouse, if there | Bluetooth or USB: arrows, Alt+Tab, wheel, right button | Works |
| 25 | Clipboard to Linux | Copy नेपाली ok in an Android app, paste into the terminal (Ctrl+Shift+V) | Same text |
| 26 | Clipboard to Android | Copy in the terminal (Ctrl+Shift+C), paste into an Android app | Same text |
| 27 | Turning | File manager large. Turn left, upright, right, upright, 5 s each | It fills the screen each time. **The dock is not left in the middle**; close the window: dock at the lower edge |
| 28 | Changing size | Split screen, drag the divider, end it; another "Desktop size" in Settings | Desktop follows; nothing is cut off |
| 29 | Dock at once | Restart; tap the folder in the dock the moment the loading screen goes. Five times | The file manager opens each time. If not, write down how often and the seconds of the start |
| 30 | Dock below a large window | Move the pointer to the lower edge | The dock comes up |

## Part 4: background and recovery

| No. | Do this | PASS only if |
|---|---|---|
| 40 | Text in an editor, not saved. Home button, 1 minute, back | Text is there |
| 41 | The same with the screen off for 60 minutes, not charging | Text is there. If not: which phone, and was "Allow background use" on? |
| 42 | Swipe DroidDesk away in the overview, open it | "Desktop is running"; the text is there. Otherwise it starts anew without an error |
| 43 | Settings, Apps, DroidDesk, **Force stop**; open it | "Desktop is off"; it starts |
| 44 | Restart the phone while the desktop runs | It starts; files are there |
| 45 | Phone call or alarm while the desktop is open | Comes back |
| 46 | A second time from 01, on a phone or profile without DroidDesk: Force stop at about 10, 40 and 80 % | Each time "Continue installation"; ends complete |
| 47 | The same with airplane mode at 5 % and at 50 % | A message that a beginner understands; continues |
| 48 | Notification: Stop | No Linux program is left |

## Part 5: what could not be tried without a phone

| No. | What | Do this | PASS only if |
|---|---|---|---|
| 60 | Sound | Install VLC or Firefox from Apps, play a video for 5 minutes; headphones in and out | Clear, no gaps; keeps playing on the right device |
| 61 | Microphone | Settings, Advanced, Microphone on. `parecord a.wav`, speak, Ctrl+C, `paplay a.wav` | Android asks once; the voice is there; Android's sign for the microphone goes away afterwards |
| 62 | Graphics without acceleration | Install `mesa-utils` from Apps. `glxinfo -B`, `glxgears` for a minute | llvmpipe; moves. Home says "Graphics: drawn by the processor" |
| 63 | Adreno, only on Snapdragon | Settings, Advanced, Graphics acceleration; restart the desktop; `glxinfo -B` | Names Adreno and draws rightly, **or** stays off with a message. The desktop must start either way |
| 64 | LXQt, MATE, KDE | Settings, Desktop environment; then 04 to 08, 20, 22, 27 | As XFCE |
| 65 | Git, Python, Node.js, GCC, VS Code, Firefox | Install from Apps, use each | Works |
| 66 | Snapshot | Make one, delete a file, restore | The file is back |
| 67 | Four hours of use | `memory.txt` at the start and the end | No steady growth |

## Deciding

- **Ready for release** needs PASS for 01 to 15, 20 to 22, 25 to 28 and 40 to 48 **on phone A and on phone B**,
  part 5 without a crash, and DEV-50 to DEV-52 with the release key.
- Any lost file, any process with rights and any black screen that stays blocks the release.
- One phone per version is the minimum. Makers change Android: Samsung, Xiaomi, Oppo and Huawei end
  apps in the background more eagerly. Name the maker with each result.
