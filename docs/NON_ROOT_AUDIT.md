# DroidDesk without root: audit of 2.1.1 and plan

25 December 2026. Decision of the owner: DroidDesk is an ordinary Android app. Working without root is
the only architecture, not a fallback. Root, Magisk, SuperSU and `su` are never needed and never asked
for.

## What 2.1.1 does

| | With root | Without root |
|---|---|---|
| Linux | Ubuntu or Kali in a real chroot | Termux packages, moved into the app's folder |
| Chosen | **First, whenever `su` grants it** | Only if there is no root |
| Ubuntu | Yes | **No.** Only an optional Debian container for single programs |

So 2.1.1 does not meet the goal: Ubuntu needs root, and the app asks for root by itself at its start.

## Every operation that depends on root

| No. | Operation | Where | Replacement without root |
|---|---|---|---|
| R1 | Looking for `su` and starting it at the start of the app | `security/src/su.rs`, `runtime/src/engine.rs` | Removed. Nothing in the app names or starts `su` |
| R2 | `droiddesk-helper root …`, 23 commands run as root | `helper/src/root.rs` | Removed. The app owns all files and does this itself |
| R3 | Private mount namespace, `mount`, `chroot(2)`, `setns` | `linux/src/chroot.rs` | PRoot: `-r` for the root folder, `-b` for `/dev`, `/proc`, `/sys`, `/tmp` and the display socket |
| R4 | Unpacking with owners, set-uid and hard links | `linux/src/rootfs.rs` | Unpacked as the app's user. PRoot shows root as the owner. Hard links become copies, because Android forbids them |
| R5 | `apt` and `dpkg` as root, watched by the helper | `runtime/src/chroot.rs`, `helper/src/root.rs` | `apt` in PRoot with `-0`, watched by the app, which may signal its own processes |
| R6 | Session as root: bus, desktop, readiness, stop | `helper/src/root.rs` | Services of the app through PRoot. Programs are found by their tracer, also after they detach |
| R7 | Finding a session after the app ended | `session-state` | The app looks itself, among its own processes |
| R8 | Snapshots, kept homes, setting a system aside | `helper/src/root.rs` | Same code, called directly |
| R9 | Copying the desktop profile in and out | `pull`, `push`, `put` | Ordinary file access |
| R10 | Repair of owners after 1.3.1 | `linux/src/rootfs.rs` | Not needed: everything belongs to the app |
| R11 | Giving up the Home role by root | `release-home-role` | Android's settings screen, as without root today |
| R12 | "Use root", "Ask for root again" | `ui/src/screens/setup.rs` | Removed |
| R13 | Launcher bridge that lets root connect | `runtime/src/bridge.rs` | Only the app's own user |
| R14 | Setting `root: auto` as the default | `config/src/lib.rs` | Removed; an old value is ignored |

Not dependent on root already: the X server, touch, keyboard, clipboard, the app's screens, the store,
updates, and the Termux runtime.

## New architecture

- **Ubuntu 24.04 in PRoot is the default** for each new installation, with XFCE, LXQt, MATE or KDE.
- The Termux runtime stays as a second choice **without root**, because it has what Ubuntu in PRoot
  lacks: hardware graphics on Adreno, and sound. Existing installations of it go on as they are.
- PRoot and its loader come inside the APK as native libraries, the only place from which every
  Android version lets an app start programs. No Termux app is needed.
- PRoot is a third-party program in C (GPL-2.0-or-later) with talloc (LGPL-3.0-or-later). It will be
  built from its source and named as such. It is not DroidDesk's code and not Rust.

## Which PRoot

| | Upstream 5.1.0 (Ubuntu's package) | Termux's fork |
|---|---|---|
| Calls that Android's filter forbids, for example `set_robust_list`, `accept`, `statx` | Program is killed | Answered or replaced (`tracee/seccomp.c`) |
| Pretended root towards D-Bus and GTK | Fails, see P5 | Translated (`fake_id0/sendmsg.c`, `getsockopt.c`) |
| Hard links on Android | Fail | `--link2symlink` |
| Nothing is left when it ends | No | `--kill-on-exit` |

The app needs the fork. Upstream only served for the first proof on a PC. Only the second line was seen in a
test; the others come from reading the source.

## First proof: real Ubuntu and XFCE without any privilege

On a PC (x86-64), with a real Ubuntu 24.04, real packages and Ubuntu's signed PRoot. The kernel sees user
10123, no capability at all, and `NoNewPrivs`. **This is no proof for a phone.**

| ID | Test | Result | Status |
|---|---|---|---|
| P1 | Unpack Ubuntu as an ordinary user, open a shell | Works | PASS |
| P2 | `apt-get update`, `apt-get install htop` | Works, `dpkg --audit` empty | PASS |
| P3 | Install Xfce with 335 packages | First run failed at `x11-common`. Cause: no `policy-rc.d`. Works with one that forbids starting services | PASS after the change |
| P4 | Time for icons | Papirus has 114,320 files. Unpacking and indexing took most of over 10 minutes | FAIL: a smaller theme is needed |
| P5 | Xfce with the pretended root of upstream | Session hangs: GTK's bus library may not send the identity 0 | FAIL, solved in Termux's fork |
| P6 | Xfce with the app's own identity | Panels, desktop and window manager after 4.7 s; typed into the terminal; 145 MB; nothing left after stopping | PASS |

## Existing installations with root

Their files belong to root, and without root the app can neither open nor delete them. **They will not
be touched.** The new Ubuntu gets a folder of its own (`files/ubuntu`), so nothing is overwritten.

- A snapshot made with 1.3.1 to 2.1.1 belongs to the app and will be restorable into the new Ubuntu.
  **Users with root should make one before they update.**
- Without a snapshot, the app will offer to copy what it can read of the old home folder, and will name
  what it cannot.

## Open

1. Building Termux's PRoot for the PC and for Android ARM64.
2. The runtime manager in Rust, then removal of R1 to R14.
3. Proof on a real ARM64 kernel (virtual machine) with Android 9's C library and its filter for system
   calls. The emulation used so far cannot run PRoot.
4. LXQt, MATE, KDE, Node.js, recovery after the app was ended, updates of the app, old snapshots.
5. **A phone.** None is available here.
