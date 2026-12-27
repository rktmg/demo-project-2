# Testing

```sh
cargo test --workspace
cargo clippy --workspace --all-targets --all-features
cargo fmt --all --check
```

These tests run on a Linux PC without a phone and without root. Some skip themselves when a tool is
missing: `Xvfb` for the X11 query, OpenGL ES (`libegl1`, `libgles2`, Mesa) for drawing.

**Nothing in this file is a result from a phone.** Tests that need one are in
[DEVICE_TEST_RESULTS.md](DEVICE_TEST_RESULTS.md).

## What the tests cover

| Area | How |
|---|---|
| Settings, names, checksums, archives, paths | Unit tests, including hostile input: `../`, symbolic links, oversized entries |
| Processes | Real programs: output, cancelling, time limits, orphaned children |
| Sound | Pipes of a real PulseAudio format on one side, a stand-in for AAudio on the other |
| Interface | `crates/ui/tests/screens.rs` taps on what is visible, as a person would, and checks the result |
| Text | `text.rs` draws with Android 9's font list and samples of its fonts: joined letters, vowel signs, CJK and its national forms |
| Screen readers | `screen_reader.rs` checks on every screen that each control has a name, a role and a place, and uses the app through them |
| Packaging | Structure of DEX, manifest, resources, ZIP and signature |
| Compliance | Checksums of bundled files and of the source of PRoot and talloc are documented |

Pictures of all screens:

```sh
EGL_PLATFORM=surfaceless DROIDDESK_SHOTS=/tmp/shots cargo test -p droiddesk-ui
```

## Android names

The compiler cannot check the names of Java methods. This compares each one, including those used by
the accessibility library, with a version of Android and demands a version check for newer ones:

```sh
cargo xtask api $ANDROID_HOME/platforms/android-28/android.jar
```

## With a real Ubuntu

Two programs use the app's own code without its screens. They need an ordinary user, never root:

- `crates/runtime/tests/ubuntu.rs`: one life cycle as a test, ignored by default.
- `crates/runtime/examples/console.rs`: a command line for everything else. Commands follow each
  other, for example `console BASE setup xfce4 start term 'id' stop`.

1. `cargo xtask host-tools` builds PRoot and the launcher for the PC. Copy `target/host-tools` to
   `BASE/lib` and the folder `assets` to `BASE/assets`.
2. Create `BASE/app/files/tmp/.X11-unix` and `BASE/app/cache`. `BASE/app` belongs to the user.
3. Start `Xvfb :5 -screen 0 1080x2160x24 -ac -nolisten tcp -noreset` and link its socket:
   `ln /tmp/.X11-unix/X5 BASE/app/files/tmp/.X11-unix/X0`
4. `cargo build -p droiddesk-runtime --example console`
5. `DROIDDESK_LIVE=BASE cargo test -p droiddesk-runtime --test ubuntu -- --ignored --nocapture`

`DROIDDESK_DESKTOP=lxqt`, `mate` or `kde` chooses another desktop.

Where Ubuntu's own server cannot be reached, the image can come from a server of your own: build with
`--features extra-ca`, name its certificate in `SSL_CERT_FILE` and the key that signed its
`SHA256SUMS` in `DROIDDESK_TEST_IMAGE_KEY`. **The app is built without that feature** and accepts
only Ubuntu's key.

### As on Android 9

The same `console`, built for `aarch64-linux-android`, ran in a virtual machine with an ARM64 kernel:
in a root folder with the C library of Android 9, as user 10123, without capabilities, with
`no_new_privs` and with a system call filter made from Android 9's own lists. PRoot was the file from
the APK. What this lacks is SELinux, Android's own services, a graphics chip and a phone's speed: QEMU
translates every instruction, about 20 to 50 times slower.

### With the real X server

`libXlorie.so` from the APK was also run outside Android, with Android 9's C library: on the PC under
emulation and in the machine above. A small test program in C plays Android's part. It calls the same functions
of the library as DroidDesk's two processes do, in the same order: start, connection, surface, size,
touch, mouse, keys, text, clipboard. Stand-ins answer for `libandroid`, EGL and OpenGL ES; the pixels
that the library hands to the graphics chip are saved as a picture. So this proves the X server, its
input and its way to the screen's buffer. **It proves nothing about a phone's graphics chip or Android's
own surfaces.** The program is in the evidence archive, because it is not part of the app.

## Results for 3.0.0

Checked on 25 and 26 December 2026 on Ubuntu 24.04. Every Linux program ran as user 10123 without a
capability and with `no_new_privs`. The packages came from Ubuntu's own server. The base image was
Ubuntu's own `ubuntu-base` in content, but was served by the test server and signed with a test key.

### PC, x86-64

| Check | Result |
|---|---|
| Installation, terminal, file manager, typing, clipboard, turning, a kept setting, restart, stop: XFCE, LXQt, MATE, KDE | Passed. 2 to 5 minutes, 0.8 to 1.7 GB, 120 to 508 MB of memory |
| Installation interrupted: cancelled at each stage, app killed, connection lost, damaged image, no space | A clear message each time; continued to the end |
| App killed while the desktop runs | Desktop found again |
| PRoot or X server killed, logout | Noticed; next start works |
| 191 real updates: killed, cancelled, taken back | Repair, safe stop and going back work |
| Git, Python, GCC, Clang, Rust, Node.js, npm, VLC, GIMP | Installed and used |
| Snapshots, kept homes, bringing over a system of 1.3.1's shape (179,000 files) | Same checksums and permissions |
| Sound and microphone, up to the call of AAudio | A tone arrives complete; the microphone opens only while a program listens |
| OpenGL, OpenGL ES, Vulkan in software; Zink on a software Vulkan device | Pictures are right |

### ARM64 kernel, Android 9 C library, Android 9 system call filter

| Check | Result |
|---|---|
| Signed image: download, check, unpack | Passed |
| XFCE: start, window with typed text, stop with nothing left | Passed, seen on a picture. Seven starts in a row worked |
| The same with the real `libXlorie.so` as the X server | Passed, wallpaper, dock, file manager, terminal with typed text, turning |
| File manager opened from the dock | Passed; see the known limit below |
| Setup of a system whose packages were already there | Passed |
| Installing Git and htop from the store, a commit and a clone | Passed |
| Python with TLS, PulseAudio client, Android launcher, `dpkg --audit`, snapshot | Passed |
| All packages of XFCE installed there from nothing | Passed, about 4½ hours in emulation. Then started, terminal and file manager used |
| LXQt, MATE, KDE, with the real `libXlorie.so`; their packages were installed beforehand | Passed: panel, wallpaper, file manager, terminal with typed text, stop with nothing left |

### The real `libXlorie.so`

| Check | Result |
|---|---|
| Starts, takes a client, shows the first picture | 230 of 230 starts, 80 of them on ARM64 |
| XFCE: wallpaper, dock, windows arrive in the buffer for the screen | Passed |
| Mouse, touch, typed text with नेपाली, Enter, through the library's own functions | Passed |
| Clipboard with नेपाली, both directions | Passed |
| Sizes 1080x2160, 2160x1080, 1170x2532, 2532x1170, 1080x1020 | Passed. The library rounds the width down to a multiple of 8 |
| The app's surface goes and comes back; the app disconnects and connects again | All windows still there |
| Lock file of a server that was killed | Does no harm |
| `-noreset` left out, as before | The server started afresh 40 times in 40 connections and once refused one |

### The signature

| Check | Result |
|---|---|
| Built-in key against Ubuntu's package `ubuntu-keyring` | The same file |
| A real signature of Ubuntu's package server, same kind and size as the image server's | Accepted with Ubuntu's archive key, refused with the image key |
| Names and files on `cdimage.ubuntu.com`, read through a web cache | As the app expects; it would take 24.04.5 |
| The image server's own signature | **Not tested**, the server could not be reached |

### The dock right after the start

The loading screen used to go as soon as the panel's program ran. Its window came later, and what was
tapped until then was lost. An earlier version of this page said this needed heavy load. That was wrong.
Now the app also waits until the session needs almost no processor time, 15 seconds at most.

| Tap at the moment the loading screen goes, XFCE on the PC | Lost before | Lost now |
|---|---|---|
| Nothing else running | 8 of 8 | 0 of 10 |
| 12 busy programs beside it | 4 of 4 | 0 of 5 |

A start on the PC now takes about 3 seconds in place of 1.

| Is the panel there at that moment? | PC | Emulated ARM64, start and one restart |
|---|---|---|
| XFCE | Yes, in all 15 starts above | Yes, both |
| LXQt | Yes, start and 3 restarts | No, 7 s later, both times |
| MATE | Yes, start and 3 restarts | First no, 2 s later; then yes |
| KDE | Yes, start and 3 restarts | No, 168 s and 165 s later |

Each start and each restart brought the panel in the end, also on the slow machine.

| The panel's program is killed | Back by itself | Back after a restart |
|---|---|---|
| XFCE, LXQt | Yes | Yes |
| XFCE, killed six times in a row | No, it gives up | Yes, 3 of 3 |
| MATE | Not within 25 s | Yes |
| KDE | Not tested | Not tested |

### A user's files

302 files and a link lay in the home folder, with checksums and rights, one with a Nepali name. On the PC all of them
were compared after each step. A file changed on purpose was noticed.

| What happened | The files |
|---|---|
| Another desktop is installed; the app is killed, then everything; it is cancelled and continued | Unchanged |
| LibreOffice is installed and everything killed while `dpkg` works, three times; then repaired | Unchanged, `dpkg --audit` empty |
| Restoring a snapshot takes 1.0 s and is killed at 17 moments before its end | Unchanged, nothing exchanged |
| A file is changed after the snapshot, then the snapshot is restored | The old one is back; the changed one is in the home folder that is kept beside it |
| The snapshot is damaged | Refused, nothing changed |
| Desktop started, restarted, stopped | Unchanged |

No kill hit the instant in which a restore exchanges the folders. That state was made by hand: the
former home folder is back, unchanged, as soon as the app is opened. Before this check it came back only with
the next start of the desktop; until then a terminal showed an empty home.

These runs found three faults, now fixed.

### GitHub Actions

On 28 December 2026 the first push to GitHub ran the workflow on another computer for the first time, with
Rust 1.100 and Android's NDK. It found three faults that the computer used until then could not show:

| Fault | Cause |
|---|---|
| The APK was not built: `out of memory` | The NDK's compiler puts the headers and code of PRoot's loader into one segment, 128 GB long |
| A lint failed | Newer Rust |
| The API check reported names that the app never calls | It skipped a file by its position in a list whose order depends on folder names |

All three are fixed and both jobs pass: 187 tests, the check of 265 libraries against known weaknesses, the APK
build and the API names for Android 28 and 36.

- Turned below a large window, XFCE's hidden dock was left standing in the middle of the upright screen.
  DroidDesk now makes it find its place again.

- An X server starts afresh when its last client leaves and drops whoever is connecting. DroidDesk
  connects and leaves while a desktop starts, so on a slow device the desktop could stay black. The
  server is now started with `-noreset`. Seen with `Xvfb`
  and with `libXlorie.so`.
- PRoot's own answer to `statx` lacked fields, so `stat -c %F` called every file empty. PCs do
  not show this, because their kernel answers.

**Known limits**

- A first run of LXQt, MATE and KDE on ARM64, while the computer was also compiling, showed them incomplete:
  no panel, or a message about a missing part. Alone on the machine all three were complete. Parts of a
  desktop wait 25 seconds for each other, so a very slow or overloaded phone may show the same. A
  restart of the desktop is the remedy.
- On a machine as slow as the emulated one, panels come after the wallpaper, KDE's nearly three minutes
  after it. The app shows the desktop after 60 seconds at the latest, so that nobody waits forever.
- MATE does not bring back a panel that was killed. A restart of the desktop does.
- Ubuntu's installation has no fonts for Nepali and other scripts. They are typed and stored rightly but
  shown as boxes until a font is installed, for Nepali `fonts-lohit-deva` (0.1 MB) from Apps. Title bars
  need a restart of the desktop. XFCE's terminal shows the letters but does not join them.

### The code

| Check | Result |
|---|---|
| `cargo test --workspace` | 187 passed, 0 failed, 2 ignored; one of these is the life cycle above, run by hand |
| `cargo fmt --check`; Clippy for PC, Android and the launcher | Clean |
| `cargo audit` | No known weakness in 265 dependencies |
| 333 Android names against API 28 and 37 | All exist or are behind a version check |
| Test APK: `aapt`, `zipalign`, `apksigner` | Accepted; signature scheme v2, development key |
| Two builds in different folders | The same file with an RSA key; with an EC key only the signature differs |
| Build without internet from the two source archives alone | All 11 files of the APK identical |
| Turnip driver built from the archived source | Identical |
| `libXlorie.so` built from its source | Same functions and texts as the bundled file; runs a desktop |
| The app inside a Java virtual machine with stand-ins: tap on "Install Ubuntu" to the desktop | Worked; a simulation |

The Java test harness is not part of the repository, because it is Java code.

## Not tested

- **Anything on a phone**: start-up, SELinux, permissions, background limits, battery, real speed
- The image and signature from `cdimage.ubuntu.com`; the server could not be reached
- `libXlorie.so` on Android itself, any graphics chip and the Adreno driver, AAudio, TalkBack
- Firefox and VS Code from their makers' repositories
- Android's update installer, an update with the release key

`adb logcat -s DroidDesk LorieNative` shows what the app does on a phone.
