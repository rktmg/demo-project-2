# Migration plan and status

## Approach

The Flutter release was the functional reference, not a text to translate. Each phase ended with
its own tests before the next one started.

| Phase | Result |
|---|---|
| 1. Audit | [AUDIT.md](AUDIT.md) |
| 2. Foundation | `core`, `config`, `security`, `process` |
| 3. Android integration | `glue`, `android`, `xtask` (classes, manifest, resources, signing) |
| 4. Linux runtime | `linux`, `helper`, `hook`, `runtime` |
| 5. X11, display, GPU | `x11`, `display`, `gpu` |
| 6. Packages and desktops | `package-manager`, desktop profiles, Android app launchers |
| 7. Interface | `ui`, desktop overlay, keyboard |
| 8. Tests, security, release | See [TESTING.md](TESTING.md) |

Changes to the suggested crate list: `helper` (the program that runs as root), `hook` and two
`shim` crates (code loaded into Linux programs), `glue` (class declarations shared by app and
packager) and `cli` (Termux and Raspberry Pi) were added, because each runs in a different
process or environment.

## Data of existing users

The application id, data folder and marker files are the same, and the old settings are read
once. An installed desktop therefore stays usable after an update that is signed with the
project's own release key.

## Feature status

"Tested" names what was really run. **Nothing has been run on an Android device or emulator**;
none was available. See TESTING.md for the methods.

| Feature | Status | Tested |
|---|---|---|
| Rooted Ubuntu: setup, session, stop | Done | Complete life cycle with real Ubuntu 24.04 (x86-64), apt and XFCE on a PC |
| Rooted Kali | Done | Unpacking its folder layout; not the image itself |
| Download of the Ubuntu or Kali image | Done | HTTP client and checksum logic; not the real download |
| Non-root Termux desktop | Done | Unpacking and relocating the real bootstrap, redirection library with x86-64 programs. **The ARM64 programs were not run.** |
| XFCE | Done | On a PC, rooted mode |
| LXQt, MATE, KDE (rooted mode, Termux command) | Done, newly selectable | Package lists and commands only |
| X server start and connection | Done | With a stand-in that has libXlorie's exact interface. **The real library was not run.** |
| Touch, trackpad, mouse, pen, keyboards | Done | Unit tests and the stand-in |
| Clipboard in both directions | Done | The stand-in |
| Turnip, Zink, llvmpipe selection | Done | Selection logic. **No GPU was used.** |
| Sound | Done | Not tested |
| App store: search, install, remove, update | Done, now also with root | Life cycle test |
| Firefox and VS Code from vendors' repositories (root) | Done | Not tested |
| VS Code, Chromium and similar, VLC as root | New | VLC installed and started as root; menu entries |
| Android apps in the Linux menu and dock | Done | Life cycle test, launcher program also as ARM64 under QEMU |
| Search over apps, folders and settings | Done | Unit tests, life cycle test |
| Snapshots | Done | Life cycle test |
| Storage overview and clean-up | Done | Unit tests |
| Terminal | Done | Life cycle test, including a program that asks a question |
| In-app updates | Done | Version, checksum and state logic. The installer session was not tested. |
| Home app, battery exemption, notification with Stop | Done | The calls, against stand-ins |
| Light and dark theme | Done | Rendered and inspected |
| Termux setup, VNC, PRoot container, menu sync | Done | Against a simulated Termux |
| Raspberry Pi USB monitor | Done | Finding the phone's address; not with a Pi |

## Intentional differences

- `MainActivity` and the desktop are two entries in the recent apps list. Before, opening the
  app could end the desktop screen.
- Input and clipboard use the X server's own events instead of `xclip`.
- The wallpaper of the Termux setup is the app's instead of a download from a wallpaper site.
- `pulseaudio` and other programs are only ended when they belong to DroidDesk or Termux.
- Text in scripts such as Devanagari uses the phone's fonts, but letters are placed one by one:
  conjuncts are readable but not joined. Chinese, Japanese and Korean app names appear as boxes
  in the app itself. The Linux desktop is not affected. This is a limit of egui and the one
  known step back from Flutter.
- Screen readers cannot read the app's own interface yet; Flutter offered basic support.

## Next

1. Run on a rooted and a non-rooted ARM64 phone, following the device checklist in TESTING.md.
2. Rebuild `libXlorie.so` from recorded sources; see [COMPLIANCE.md](../COMPLIANCE.md).
3. Text shaping and accessibility in the interface.
