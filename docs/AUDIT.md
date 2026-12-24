# Audits

[Audit of 2.0.0](#audit-of-200) is at the end.

## Audit of 1.3.1

Reference: <https://github.com/orailnoor/DroidDesk>, version 1.3.1, commit `5dd59ff`.

### What it was made of

118 files in the repository.

| Language | Files | Role |
|---|---|---|
| Dart (Flutter) | 18 | All screens; talks to Android through one `MethodChannel`, `com.droiddesk/core`, with about 50 methods |
| Kotlin | 22 | Installation, sessions, packages, updates, desktop screen, services |
| Java | 12 | Termux:X11's view and input classes, adapted |
| C, C++ | 3 | `socket_hook.c` (path redirection), `close_range_hack.c`, `compositor_jni.cpp` |
| Shell | 3 | Stand-alone Termux setup (1103 lines), Raspberry Pi client, dependency download |
| AIDL | 1 | Passing the X11 connection between processes |
| Prebuilt | 6 libraries, 1 archive | `libXlorie.so`, PRoot, talloc, shmem, socket hook; Termux bootstrap |

### How it worked

- **Rooted phones:** Ubuntu or Kali NetHunter is unpacked into the app's folder and entered with
  `chroot` through `su`. Setup, session and package work were long shell programs put together
  as strings.
- **Other phones:** a Termux bootstrap built for `com.termux` is relocated: text files are
  rewritten, and an `LD_PRELOAD` library redirects the paths compiled into the programs.
- **Display:** Termux:X11's X server (`libXlorie.so`, a port of X.Org) runs in a second Android
  process, `:x11`. The app draws its buffers with OpenGL ES.
- **GPU:** Adreno through Turnip and Zink, others in software with Mesa's llvmpipe.
- **Android limits:** the target is API 28, because later targets may not execute files from
  the app's data directory.

### Differences between the description and the code

| Described | Found |
|---|---|
| XFCE, LXQt, MATE and KDE | The app always chose XFCE. Without root, any other choice was turned into XFCE. The Termux script had the choices commented out. |
| Ubuntu, Debian, Kali | Rooted: Ubuntu and Kali. Debian existed only as an optional PRoot container. The Termux script always installed Ubuntu. |
| Auto-patcher for VS Code, Chrome, VLC as root | The troubleshooting guide described `/usr/local/bin/patch-root-binaries.sh`. No such code existed. |
| App store in both modes | Search and updates always used the non-root runtime and failed on rooted phones. |
| Kali support | The archive has an extra top-level directory, so the readiness check after unpacking failed. |

### Unused parts

`libproot.so`, `libproot-loader.so`, `libtalloc.so` and `libandroid-shmem.so` were packaged but
never loaded; the project's own compliance record lists the last two as release blockers because
their origin is unknown. `compositor_jni.cpp` was a stub whose function names matched no class.
`fetch_deps.sh` wrote to fixed paths on one developer's Mac. The bundled JetBrains Mono files
were empty. An Alpine download was defined but could not be selected.

### Security findings

| Finding | Now |
|---|---|
| Any Android app could connect to the launcher socket and open apps in DroidDesk's name | The peer's user id is checked; only DroidDesk itself and root are accepted |
| `/tmp/android_intent_pipe` was writable by everyone | Removed |
| Root file systems were downloaded without verification | Checked against the publisher's `SHA256SUMS` |
| VNC listened on all interfaces with the default password `123456`, which was also printed at every start | Random password, only local connections unless allowed, shown once |
| Shell command strings run as root, containing package and file names | One root program with fixed commands; names are validated and passed as arguments |
| Bind mounts were made in the phone's global mount namespace. Deleting the root file system while they existed could have deleted shared storage. | Mounts live in a private namespace and vanish with the session. Removal refuses to cross file systems. |
| Stopping ended only `su`; the desktop kept running | Every process inside the root file system is found and ended |
| `android:usesCleartextTraffic`, all-files access, visibility of all packages requested | Not requested; nothing needs them at this target |
| Updates were trusted by package name | The certificate must match the installed app |

### Performance findings

The clipboard was compared every 800 ms by starting `xclip`, also through `su`. The X server
reports changes itself, so nothing polls now. Desktop settings were overwritten at every start
without root, undoing the user's changes; they are now written once.

### Native code that stays

| Component | Why |
|---|---|
| `libXlorie.so` (C) | This is the X.Org server with Termux:X11's Android backend, several hundred thousand lines. It stays as it is behind `droiddesk-x11`; [its source](../vendor/libXlorie/README.md) is known. **It has not been rewritten in Rust.** |
| Termux and Ubuntu packages, Mesa, Turnip, XFCE | Independent programs that DroidDesk installs. |
| Android framework | Reached through JNI. |

## Audit of 2.0.0

Done on 25 December 2026, after the first delivery of the rewrite. This time the ARM64 programs
were run: with the C library of Android 9, under QEMU, and with real ARM64 packages where a server
was reachable. That showed errors which tests on x86-64 could not show.

**The non-root desktop of 2.0.0 could not have worked on any phone** (first row).

| Found | Cause | Now | Covered by |
|---|---|---|---|
| Without root, no package could be installed | The program behind `dpkg` took the wrong parent folder for the app's | Finds and verifies its place | `helper` unit test, `native_e2e` |
| Unpacking a package without root wrote over the running system; Node.js and VS Code failed | `hook` also redirected relative names, taken over from 1.3.1 | Only absolute names | `hook` unit tests, `native_e2e` |
| Letters of Nepali were not joined; Chinese, Japanese and Korean were boxes | egui 0.31 places letters one by one and only knew three font files | egui 0.38 shapes text. All fonts that the phone lists are used, ordered by its language | `ui/tests/text.rs` |
| Screen readers found nothing | egui draws pixels; nobody described them to Android | Every control has a name, role, state and actions, passed on through AccessKit | `ui/tests/screen_reader.rs` |
| The file manager was wider than the screen | Thunar warns the root user in one line that GTK cannot wrap. 776 pixels were more than 720, and window managers do not maximize what does not fit | Smaller text in that bar; what is still too wide starts at the left edge | `chroot_e2e` |
| Rooted: changes to theme, text size or wallpaper were lost at every start | All settings were copied over, as in 1.3.1 | Only the dock is updated. Clearing the cache does not matter either | `chroot_e2e` |
| Without root there was only XFCE | 1.3.1 forced it | All four, also changeable later in Settings | `native_e2e`, `ui/tests/screens.rs` |
| KDE on Ubuntu had no window manager | It is only a recommended package there | Named, together with the system settings | `chroot_e2e` with KDE |
| LXQt asked for a window manager and waited; it also installed a login manager and 655 packages | Metapackage, no default configuration, wrong start program | `lxqt-core` with Openbox, 210 packages, its own start script | `chroot_e2e` with LXQt |
| MATE opened three error messages and had a black background | Ubuntu's layout needs packages that are only recommended; Caja does not draw the desktop for root | MATE's own layout, DroidDesk's wallpaper | `chroot_e2e` with MATE, by eye |
| KDE could lock a screen that nobody could unlock | The Linux root user has no password | No automatic lock; the phone has its own | `linux` unit test |
| Turning the phone could open the display settings of XFCE | Its default for new screen modes | Off | By eye |
| The Ubuntu image was fixed to 24.04.4 | Name in the program | The newest point release in the publisher's checksum list, now 24.04.5 | `runtime` unit test |
| Ubuntu and Kali got no updates for bash, dpkg, apt, dbus and Python | A list meant for the relocated Termux system was used for both | Everything is updated in Ubuntu and Kali | `package-manager` unit test, `chroot_e2e` |
| Removing a library could remove the desktop with it | `apt-get remove -y` takes dependent packages along | The plan is checked first | `package-manager` unit test, `native_e2e` |
| The Termux command installed `mesa-zink` 22 | TUR's old package replaces the current Mesa, which KWin needs | `mesa`, which contains Zink | Package recipes |
| A long text pasted by the keyboard froze the screen | libXlorie sleeps 2.5 ms after each character, on the calling thread | A queue on its own thread | Android layer in the JVM |
| `COMPLIANCE.md` named a wrong commit for libXlorie | Only looked at the interface | Exact commit, submodules and local change, with evidence | `xtask` unit test for the checksums |
| Versions of the bootstrap's packages were not listed | | Exact release; all 79 packages with source and license | `xtask` unit test |

### System calls on Android 9

Android ends an app that uses a system call missing from its list. The list was taken from
Android's source, tag `android-9.0.0_r1`.

- The app's library, helper, hook and command contain no direct call outside of it.
- All 307 programs that ran in the non-root life cycle, among them apt, dpkg and bash, were
  recorded. None of the 82 different calls is forbidden.
- libXlorie asks for System V shared memory, which is forbidden. Its source shows that it tests
  this with a signal handler first.
