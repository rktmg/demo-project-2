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
| 11. Without root, 3.0.0 | [NON_ROOT_AUDIT.md](NON_ROOT_AUDIT.md), [PLAN_3.0.md](PLAN_3.0.md): Ubuntu in PRoot is the only runtime |

## Data of existing users

The application id is the same, so 3.0 replaces an earlier version if it has the same key. It uses a new
folder and does not touch the old ones. See [UPGRADE_COMPATIBILITY.md](UPGRADE_COMPATIBILITY.md).

## Feature status

How each was tested is in [TESTING.md](TESTING.md). **Nothing has run on an Android device or emulator.**

| Feature | Status |
|---|---|
| Installation with one tap, progress, cancel, continue | Verified with a real Ubuntu, x86-64; on ARM64 see TESTING.md |
| XFCE, LXQt, MATE, KDE: start, windows, typing, turning, restart, stop | Verified, x86-64 |
| Terminal, file manager, editor, apt, updates, going back, repair | Verified |
| Git, GCC, Clang, Rust, Python, Node.js, npm | Verified |
| Snapshots, kept homes, systems set aside | Verified |
| Files and snapshots of 1.3.1 to 2.1.1 | Verified on a PC |
| Sound and microphone up to the app | Verified. AAudio itself: not tested |
| Clipboard | Between X programs: verified. With Android: simulation |
| Touch, trackpad, mouse, pen, keyboards, screen readers | Unit tests and simulation |
| X server `libXlorie.so` | Not tested; stand-ins only |
| Software graphics (OpenGL, GLES, Vulkan) | Verified |
| Graphics acceleration on Adreno | Path up to the driver verified with a software Vulkan device; the driver itself: not tested |
| Firefox and VS Code from their makers' repositories | Not tested, the servers were not reachable |
| Update inside the app, Home app, battery exemption, notification | Unit tests and simulation |

## Gone since 2.1.1

- Root, Kali, the Termux runtime
- The command `droiddesk` for the Termux app, with VNC and the Raspberry Pi client. It stays in the
  history; the last version is commit `1a18b3a`

## Known limits

- PRoot makes programs that open many files slower. Snap, Flatpak, Docker and systemd do not work.
- Screen readers read the app and the controls above the desktop, not the Linux programs. Headings
  are announced as text, because the library in use does not pass that property on.
- KDE is moving to Wayland only. If the installed Plasma has no X11 session any more, the setup says so.
- Android 12 and later may end programs when an app has more than 32 processes. KDE alone has about 20.

## Next

1. Run on ARM64 phones, following [DEVICE_TEST_RESULTS.md](DEVICE_TEST_RESULTS.md).
2. Build `libXlorie.so` from its recorded source; see [COMPLIANCE.md](../COMPLIANCE.md).
