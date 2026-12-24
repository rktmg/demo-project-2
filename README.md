# DroidDesk

A Linux desktop on an Android phone, written in Rust.

DroidDesk installs a complete desktop with windows, files, terminal, browser and thousands of
packages, and shows it on the phone or on a connected monitor. It is not an emulator: programs
run directly on the phone's processor.

> **Version 2.0.0 is a rewrite and has not yet run on a phone.** It was tested on a PC as far as
> that is possible. [docs/TESTING.md](docs/TESTING.md) lists what was tested and what was not.
> Back up your data before trying it.

## Features

- Works with and without root, on ARM64 phones with Android 9 or later
- Rooted: Ubuntu or Kali with XFCE, LXQt, MATE or KDE Plasma
- Not rooted: Termux packages with XFCE
- Hardware graphics on Adreno through Turnip and Zink
- Touch, trackpad mode, mouse, pen, and real or on-screen keyboards
- App store, terminal, snapshots, storage overview
- Android apps in the Linux menu and dock, shared clipboard
- Can replace the phone's home screen

## Install

Download the APK from the [releases](https://github.com/orailnoor/DroidDesk/releases), open it
and follow the setup. It downloads several hundred megabytes.

An APK that you build yourself has a different signature. Android then asks you to uninstall the
existing app first, **which deletes your Linux files**.

## Inside the Termux app

As an alternative, `droiddesk` sets up a desktop in
[Termux](https://f-droid.org/en/packages/com.termux/), shown by the
[Termux:X11](https://github.com/termux/termux-x11/releases/tag/nightly) app or over VNC. Copy
`droiddesk-termux` to the phone and run:

```sh
install -m 700 droiddesk-termux $PREFIX/bin/droiddesk
droiddesk setup
droiddesk start
```

| Before | Now |
|---|---|
| `bash setup.sh` | `droiddesk setup` |
| `bash ~/start-x11.sh` | `droiddesk start` |
| `bash ~/start-vnc.sh` | `droiddesk vnc` |
| `bash ~/start-proot.sh` | `droiddesk shell` |
| `bash ~/proot-menu-sync.sh` | `droiddesk sync` |
| `bash ~/stop-linux.sh` | `droiddesk stop` |
| `pi-launch_phone.sh` | `droiddesk pi` |

## On a monitor

With USB-C video output, an adapter is enough. Without it, a Raspberry Pi can show the desktop
over USB:

1. On the phone, in Termux: `droiddesk setup --vnc`, allow other devices, then `droiddesk vnc`.
2. On the Pi: `sudo apt install tigervnc-viewer`, build `droiddesk` with
   `cargo build --release -p droiddesk-cli`.
3. Connect the cable, turn on USB tethering on the phone, and run `droiddesk pi`.

## Problems

- **The desktop stops in the background:** allow background use on the home screen. Some phones
  also limit the number of background processes; see
  [dontkillmyapp.com](https://dontkillmyapp.com).
- **A program refuses to run as root** (rooted mode): programs from the store and `apt` are
  handled. For others, try the option `--no-sandbox`.
- **Something else:** `adb logcat -s DroidDesk LorieNative` shows details. Setup and package
  logs can be copied in the app.

## Development

| Document | |
|---|---|
| [BUILDING.md](docs/BUILDING.md) | Build the APK with one command |
| [ARCHITECTURE.md](docs/ARCHITECTURE.md) | Crates and processes |
| [TESTING.md](docs/TESTING.md) | Tests, results, device checklist |
| [AUDIT.md](docs/AUDIT.md) | The Flutter version, and what was wrong with it |
| [MIGRATION.md](docs/MIGRATION.md) | Plan and status of every feature |
| [RELEASING.md](RELEASING.md) | Keys and releases |

The application is Rust. The X server, `libXlorie.so`, is an unmodified part of Termux:X11
written in C, and the Linux programs are what their projects publish.

## License

GPL-3.0-only, see [LICENSE](LICENSE), [NOTICE.md](NOTICE.md) and
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Created by
[orailnoor](https://www.youtube.com/@orailnoor). Independent of Termux, Termux:X11, TUR,
Canonical, Ubuntu, Debian and Kali.
