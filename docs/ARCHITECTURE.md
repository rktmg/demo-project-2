# Architecture

```text
 Android app process                         :x11 process
┌──────────────────────────────┐            ┌─────────────────────────┐
│ classes.dex: declarations    │            │ libXlorie.so (C, X.Org) │
│   │ JNI                      │  X11 fd    │   started by android    │
│ android ── ui ── runtime     │◄──────────►│   control socket (x11)  │
│   └── libXlorie.so (viewer)  │            └────────────┬────────────┘
└───┬───────────────────┬──────┘                         │ X11 socket
    │ starts            │ sound, two pipes                │
┌───┴───────────────────┴─────────────────────────────────┴──────────┐
│ PRoot (C), an ordinary child process                               │
│   follows Ubuntu's programs and translates their paths             │
│   ┌──────────────────────────────────────────────────────────────┐ │
│   │ Ubuntu 24.04: D-Bus, PulseAudio, desktop, apt, your programs │ │
│   └──────────────────────────────────────────────────────────────┘ │
└────────────────────────────────────────────────────────────────────┘
```

Everything runs as the one user that Android gave to the app. There is no other user and no privilege.

| Crate | Contents | `unsafe` |
|---|---|---|
| `core` | Errors, paths, progress, file helpers | forbidden |
| `config` | Settings and import of the old ones | none |
| `security` | Name checks, checksums, peer identity | none |
| `process` | Running, streaming, cancelling and ending programs | none |
| `linux` | Ubuntu's image and settings, PRoot's command line, desktop profiles, launchers, snapshots, systems of 1.x and 2.x | none |
| `gpu` | Choice of driver and its environment | none |
| `package-manager` | apt and dpkg | none |
| `x11` | X server environment, connection hand-over, screen size | none |
| `display` | Gestures, keys, scaling | none |
| `runtime` | The engine: state, tasks, store, updates (`engine`); installation, packages and session (`ubuntu`); sound. Independent of Android through the `Platform` trait | none |
| `ui` | Screens and overlay with egui; EGL in `render.rs`; the phone's fonts in `fonts.rs` | EGL and OpenGL ES calls, mapping font files |
| `shim-launch` | The program inside Ubuntu that asks the app to open an Android app, without a C library | system calls |
| `glue` | Declarations of the Java classes | forbidden |
| `android` | JNI, activities, services, input, AAudio | JNI pointers, windows, sound, logging |
| `xtask` | Build and packaging, also of PRoot | none |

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

## PRoot

Android lets no app change its root folder, mount, or own files of several users. PRoot gives Ubuntu
the impression of all that. It starts a program with `ptrace`, and before each system call that names a
file it puts the real path in place of the one that the program believes in. `linux/src/proot.rs` holds
the whole command line.

- Ubuntu's programs believe to be root, because `apt` insists on it. The kernel knows only the app's
  user, who can do nothing else.
- PRoot answers the system calls that Android's filter forbids to apps.
- Hard links, which Android forbids to apps, are imitated with symbolic links.
- Some files of `/proc` that Android hides are replaced by made-up ones of an idle machine.
- With PRoot everything ends that runs in it. A session is one PRoot process, so nothing can be left
  behind. Its number is in `files/tmp/session.pid`: if Android ends the app and leaves the desktop
  running, the next start finds it again.

Translating costs time for each system call that names a file. Calculations run at full speed.
PRoot is no wall: a program in Ubuntu has the rights of the app, no more and no less.

PRoot and its loader are in the APK under the names `libproot.so` and `libproot-loader.so`, because
Android unpacks only such names, into a folder from which programs may be started.

## Where things are

| Folder in the app's private storage | Content |
|---|---|
| `files/ubuntu` | Ubuntu. The home folder is `files/ubuntu/root` |
| `files/ubuntu-previous-DATE` | A system that was set aside |
| `files/tmp`, `files/tmp/u` | The X server's socket; `/tmp` of Ubuntu |
| `files/snapshots`, `files/downloads`, `files/proc` | Snapshots; the image while it is loaded; stand-ins for `/proc` |
| `files/rootfs`, `files/usr`, `files/home` | Systems of 1.x and 2.x. Only read, unless the user deletes one |

## Installation

`UbuntuRuntime::install` is a list of steps that each look at what is there already. So it can be
repeated after any interruption, and changing the desktop is the same function. Ubuntu is unpacked
beside its final place and moved there at the end. A desktop counts as installed only when dpkg lists
every package as complete, its program is there and answers, and the file `etc/droiddesk-desktop` was
written as the last step.

## Sound

PulseAudio in Ubuntu writes into a named pipe in `/tmp/pulse`. A thread of the app reads it and plays it
with AAudio. The loudspeaker is open only while something is heard. The microphone goes the other way,
through a second pipe that exists only if the user allowed it; the device is opened when a program
empties the pipe, which means that it listens.

## Graphics

Programs draw with Mesa's llvmpipe on the processor. The APK also has Mesa's Turnip driver for Adreno,
built for KGSL, the interface of Android's kernels. It is off. Where `/dev/kgsl-3d0` exists, the user can
turn it on; it stays on only if `vulkaninfo` then finds the chip. OpenGL goes through Zink. Finished
pictures reach the X server through memory.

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
