# Architecture

```text
 Android app process                         :x11 process
┌──────────────────────────────┐            ┌─────────────────────────┐
│ classes.dex: declarations    │            │ libXlorie.so (C, X.Org) │
│   │ JNI                      │  X11 fd    │   started by android    │
│ android ── ui ── runtime     │◄──────────►│   control socket (x11)  │
│   └── libXlorie.so (viewer)  │            └────────────┬────────────┘
└──────────────┬───────────────┘                         │ X11 socket
               │ starts                                  │
   ┌───────────┴────────────┐                            │
   │ without root           │ with root                  │
   │ Termux programs        │ su ─► helper ─► chroot ────┤
   │ + hook (LD_PRELOAD) ───┼────────────────────────────┘
   └────────────────────────┘
```

| Crate | Contents | `unsafe` |
|---|---|---|
| `core` | Errors, paths, progress, file helpers | forbidden |
| `config` | Settings and import of the old ones | none |
| `security` | Name checks, checksums, peer identity, finding `su` | none |
| `process` | Running, streaming, cancelling and ending programs | none |
| `linux` | Bootstrap, relocation, root file systems, desktop profiles, launchers, snapshots | none |
| `gpu` | Choice of driver and its environment | none |
| `package-manager` | apt and dpkg | none |
| `x11` | X server environment, connection hand-over, screen size | none |
| `display` | Gestures, keys, scaling | none |
| `runtime` | The engine: state, tasks, store, updates. Independent of Android through the `Platform` trait | none |
| `ui` | Screens and overlay with egui; EGL in `render.rs`; the phone's fonts in `fonts.rs` | EGL and OpenGL ES calls, mapping font files |
| `helper` | The only program that runs as root; also `dpkg` in the relocated system | none |
| `hook` | Redirects paths inside Termux programs | libc interposition |
| `shim-launch`, `shim-close-range` | Small objects used inside Ubuntu, without a C library | system calls |
| `glue` | Declarations of the Java classes | forbidden |
| `android` | JNI, activities, services, input | JNI pointers, windows, logging |
| `cli` | `droiddesk` for Termux and Raspberry Pi | forbidden |
| `xtask` | Build and packaging | none |

Every `unsafe` block states why it is sound; Clippy rejects one that does not.

## Why there is a DEX file

Android creates activities, services and views by class name, so classes must exist. `xtask`
writes them directly as `classes.dex` from the tables in `droiddesk-glue`. There is no Java or
Kotlin source. The classes contain only `native` declarations, constructors that call their
parent, and `System.loadLibrary`. All behaviour is in `droiddesk-android`. The same tables are
used to register the functions, so a mismatch stops the app at start with a clear message.

Two names, `com.termux.x11.LorieView` and `CmdEntryPoint`, are compiled into `libXlorie.so`.

## Two processes for X11

The X server cannot be stopped cleanly and shares global state with the viewer code in the same
library. It therefore has its own process, which ends with the session. The app connects to a
socket in its private folder, both sides check the other's user id, and the connection is passed
as a file descriptor.

## Root

The app itself never runs as root. `su` starts exactly one program, the helper, with a fixed set
of commands. It creates a private mount namespace, mounts what the system needs, changes root
and runs the command. When the last process ends, the kernel removes the mounts.

## Without root

Termux's packages contain the path `/data/data/com.termux`. Text files are rewritten after
installation; `dpkg` is started through the helper, which repeats this for new packages; paths
inside programs are redirected by `hook` at run time.

## Drawing and battery

Each surface has a thread that sleeps until there is input, a change of state or a due
animation. With nothing to do it uses no processor time. OpenGL textures are kept when Android
takes the window away.

The wake lock is held only while Linux or an installation runs, with a notification.

## Text

Android lists its fonts in `/system/etc/fonts.xml`. `ui` offers all of them to egui, which asks for a
font whenever it meets a character that it cannot draw yet. The files are mapped into memory, not
copied. For characters shared by Chinese, Japanese and Korean, the phone's language decides the order.

## Screen readers

egui describes each frame as an AccessKit tree: names, roles, states and actions. `accesskit_android`
turns it into Android's node objects. The class `DdNodeProvider` only forwards the questions of the
system. The descriptions are made from the first question on, so they cost nothing when no screen
reader runs. The picture of the Linux desktop is announced as such; its contents are not described.

## Android version

The app targets API 28 on purpose. From API 29 on, SELinux forbids executing files in the app's
data folder, which is where Linux is installed. Google Play does not accept such a target, so the
app is distributed as an APK, as before.
