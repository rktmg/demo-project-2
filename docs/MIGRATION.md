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
| 9. Second audit, 2.1.0 | [AUDIT.md](AUDIT.md#audit-of-200): text, accessibility, Android 9, non-root runtime, all desktops, sources |
| 10. Release audit, 2.1.1 | [RELEASE_AUDIT_2.1.0.md](RELEASE_AUDIT_2.1.0.md): data safety, snapshots, package work, intents, honest results |

Changes to the suggested crate list: `helper` (the program that runs as root), `hook` and two
`shim` crates (code loaded into Linux programs), `glue` (class declarations shared by app and
packager) and `cli` (Termux and Raspberry Pi) were added, because each runs in a different
process or environment.

## Data of existing users

The application id, data folder and marker files are the same, and the old settings are read
once. An installed desktop therefore stays usable after an update that is signed with the
project's own release key. The marker files keep their meaning, and settings that the user made on
the desktop are not touched. An APK signed with any other key cannot be installed over 1.3.1.

## Feature status

"Tested" names what was really run. **Nothing has been run on an Android device or emulator**;
none was available. "Android 9 userspace" means: as ARM64 programs with Android 9's own C library
and linker, under QEMU on a PC. See TESTING.md for the methods.

| Feature | Status | Tested |
|---|---|---|
| Rooted Ubuntu: setup, updates, session, stop | Done | Complete life cycle with real ARM64 Ubuntu 24.04 in the Android 9 userspace, and on x86-64 |
| Rooted Kali | Done | Its folder layout and the choice of the image; **not the image itself**, its server was not reachable |
| Download of the Ubuntu or Kali image | Done | Newest version, resuming, damaged and missing checksums, against a local server; not the real download |
| Non-root Termux desktop | Done | Complete life cycle in the Android 9 userspace with the real bootstrap, apt, dpkg and bash. **Desktop programs were stand-ins**, because Termux's servers were not reachable |
| XFCE | Done | Real sessions, ARM64 and x86-64 |
| LXQt, MATE, KDE | Done, now also without root | Real sessions on Ubuntu, x86-64. Without root: package names against Termux's recipes, and stand-ins |
| X server start and connection | Done | With a stand-in; every name and signature against libXlorie's exact source. **The real library was not run** |
| Touch, trackpad, mouse, pen, keyboards | Done | Unit tests and the stand-in |
| Clipboard in both directions | Done | The stand-in |
| Rotation | Done | App side against the stand-in; all four real desktops on a screen that was turned |
| Turnip, Zink, llvmpipe selection | Done | Selection logic, package names. **No GPU was used** |
| Rooted mode: graphics | Software only, as before | Ubuntu's Mesa has no driver for Android's graphics interface |
| Sound without root | Done | Start of PulseAudio against a stand-in; **no sound was heard** |
| Rooted mode: sound | **Missing, as before** | |
| App store: search, install, remove, update | Done, now also with root | Both life cycles, including 63 real updates on ARM64 |
| Firefox and VS Code from vendors' repositories (root) | Done | Not tested |
| Node.js without root | Done | Life cycle, with a stand-in package |
| VS Code, Chromium and similar, VLC as root | New | VLC installed and started as root; menu entries |
| Android apps in the Linux menu and dock | Done, menu on all desktops | Life cycle test |
| Search over apps, folders and settings | Done | Unit tests, life cycle test |
| Snapshots | Done | Life cycle test |
| Storage overview and clean-up | Done | Unit tests |
| Terminal | Done | Both life cycles |
| In-app updates | Done | Version, checksum and state logic. The installer session was not tested |
| Home app, battery exemption, notification with Stop | Done | The calls, against stand-ins |
| Light and dark theme | Done | Rendered and inspected |
| Text in Nepali, Hindi, Japanese, Chinese, Korean and others | Done | Rendered and inspected, with Android 9's font list and samples of its fonts |
| Screen readers | New | Android's node objects and events, read by a simulated reader. **Not with TalkBack** |
| Termux setup, VNC, PRoot container, menu sync | Done | Against a simulated Termux |
| Raspberry Pi USB monitor | Done | Finding the phone's address; not with a Pi |

## Intentional differences

- `MainActivity` and the desktop are two entries in the recent apps list. Before, opening the
  app could end the desktop screen.
- Input and clipboard use the X server's own events instead of `xclip`.
- The wallpaper of the Termux setup is the app's instead of a download from a wallpaper site.
- `pulseaudio` and other programs are only ended when they belong to DroidDesk or Termux.
- Relative file names are no longer redirected inside Termux programs; see the audit of 2.0.0.
- Rooted LXQt is `lxqt-core` with Openbox instead of the full metapackage.

## Known limits

- Screen readers read the app and the controls above the desktop, not the Linux programs. Headings
  are announced as text, because the library in use does not pass that property on. Typing works
  through the keyboard; entering text by voice commands does not.
- KDE is moving to Wayland only. If the installed Plasma has no X11 session any more, the setup says
  so.
- Rooted mode has neither graphics acceleration nor sound. 1.3.1 had neither.

## Next

1. Run on a rooted and a non-rooted ARM64 phone, following the device checklist in TESTING.md.
2. Build `libXlorie.so` from its recorded source; see [COMPLIANCE.md](../COMPLIANCE.md).
3. Sound for rooted mode.
