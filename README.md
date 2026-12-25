# DroidDesk

Ubuntu with a complete desktop on an Android phone. The app is written in Rust.

**Download the app, install it, open it, tap "Install Ubuntu", tap "Start desktop".** That is all. It
needs no root, no Termux and no commands. Programs run directly on the phone's processor; it is not an
emulator, and everything stays on the phone.

> **Version 3 has not yet run on a phone.** Its programs were tested as an ordinary user without any
> privilege, on a PC and on a real ARM64 Linux kernel with Android 9's C library and system call
> filter. [docs/TESTING.md](docs/TESTING.md) says what was tested and what was not,
> [docs/DEVICE_TEST_RESULTS.md](docs/DEVICE_TEST_RESULTS.md) what a phone still has to show. There is
> no release yet.

## Features

- Ubuntu 24.04 with everything from its archive, on ARM64 phones with Android 9 or later
- XFCE, LXQt, MATE or KDE Plasma, changeable later. DroidDesk's dock and touch-friendly layout come
  with XFCE
- Touch, trackpad mode, mouse, pen, and real or on-screen keyboards; shared clipboard
- Sound, and the microphone if you allow it
- App store with updates and a way back, terminal, snapshots, storage overview
- An installation that was interrupted continues where it stopped
- Android apps in the Linux menu and dock. Can replace the phone's home screen
- Works with screen readers, and shows text in all scripts that the phone has fonts for
- Graphics are drawn by the processor. On phones with a Snapdragon processor, an experimental driver
  for the graphics chip can be turned on

## What you need

About 2 GB of free storage for XFCE or LXQt, 2.5 GB for MATE, 3.5 GB for KDE, and an internet
connection for the installation.

An APK that you build yourself has a different signature. Android then asks you to uninstall an
existing DroidDesk first, **which deletes your Linux files**.

## Coming from version 1 or 2

Version 3 works without root only, and always with Ubuntu. It does not start older systems, and does
not change or delete them either. Under Settings, Storage you can copy their files into Ubuntu as far
as an app may read them, and restore your snapshots.

The command `droiddesk` for the Termux app and the Raspberry Pi is not part of version 3. It stays in
the source of 2.1.1.

## Problems

- **The desktop stops in the background:** allow background use on the home screen. Some phones
  also limit the number of background processes; see
  [dontkillmyapp.com](https://dontkillmyapp.com).
- **A program refuses to run as root:** Ubuntu's only user is called root here. The phone knows it as
  an ordinary app without rights. Programs from the store and `apt` are handled. For others, try the
  option `--no-sandbox`.
- **Snap and Flatpak do not work**, and neither does Docker: they need rights that no app has.
- **Something else:** `adb logcat -s DroidDesk LorieNative` shows details. Logs of installations can
  be copied in the app.

## Development

| Document | |
|---|---|
| [BUILDING.md](docs/BUILDING.md) | Build the APK with one command |
| [ARCHITECTURE.md](docs/ARCHITECTURE.md) | Crates and processes |
| [TESTING.md](docs/TESTING.md) | Tests and results |
| [DEVICE_TEST_PLAN.md](docs/DEVICE_TEST_PLAN.md) | How to test on a phone, step by step |
| [RELEASE_REPORT_3.0.0.md](docs/RELEASE_REPORT_3.0.0.md) | What is verified, what is not, what blocks a release |
| [NON_ROOT_AUDIT.md](docs/NON_ROOT_AUDIT.md), [PLAN_3.0.md](docs/PLAN_3.0.md) | Why version 3 is built as it is |
| [MIGRATION.md](docs/MIGRATION.md) | Status of every feature |
| [SECURITY_REVIEW.md](docs/SECURITY_REVIEW.md) | What is trusted, and findings |
| [RELEASING.md](RELEASING.md) | Keys and releases |

The application is Rust. Three parts are C or C++ programs of other projects: the X server
([Termux:X11](vendor/libXlorie/README.md)), [PRoot with talloc](vendor/proot/README.md), and
[Mesa's Turnip](vendor/turnip/README.md). Ubuntu's programs are what their projects publish.

## License

GPL-3.0-only, see [LICENSE](LICENSE), [NOTICE.md](NOTICE.md) and
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Created by
[orailnoor](https://www.youtube.com/@orailnoor). Independent of Canonical, Ubuntu, Termux,
Termux:X11, PRoot and Mesa.
