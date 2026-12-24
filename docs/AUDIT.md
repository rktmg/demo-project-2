# Audit of DroidDesk 1.3.1

Reference: <https://github.com/orailnoor/DroidDesk>, version 1.3.1, commit `5dd59ff`.

## What it was made of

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

## How it worked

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

## Differences between the description and the code

| Described | Found |
|---|---|
| XFCE, LXQt, MATE and KDE | The app always chose XFCE. Without root, any other choice was turned into XFCE. The Termux script had the choices commented out. |
| Ubuntu, Debian, Kali | Rooted: Ubuntu and Kali. Debian existed only as an optional PRoot container. The Termux script always installed Ubuntu. |
| Auto-patcher for VS Code, Chrome, VLC as root | The troubleshooting guide described `/usr/local/bin/patch-root-binaries.sh`. No such code existed. |
| App store in both modes | Search and updates always used the non-root runtime and failed on rooted phones. |
| Kali support | The archive has an extra top-level directory, so the readiness check after unpacking failed. |

## Unused parts

`libproot.so`, `libproot-loader.so`, `libtalloc.so` and `libandroid-shmem.so` were packaged but
never loaded; the project's own compliance record lists the last two as release blockers because
their origin is unknown. `compositor_jni.cpp` was a stub whose function names matched no class.
`fetch_deps.sh` wrote to fixed paths on one developer's Mac. The bundled JetBrains Mono files
were empty. An Alpine download was defined but could not be selected.

## Security findings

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

## Performance findings

The clipboard was compared every 800 ms by starting `xclip`, also through `su`. The X server
reports changes itself, so nothing polls now. Desktop settings were overwritten at every start
without root, undoing the user's changes; they are now written once.

## Native code that stays

| Component | Why |
|---|---|
| `libXlorie.so` (C) | This is the X.Org server with Termux:X11's Android backend, several hundred thousand lines. It stays as it is, unmodified, behind `droiddesk-x11`. **It has not been rewritten in Rust.** |
| Termux and Ubuntu packages, Mesa, Turnip, XFCE | Independent programs that DroidDesk installs. |
| Android framework | Reached through JNI. |
