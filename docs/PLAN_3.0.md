# DroidDesk 3.0: migration plan

One app, one way: **download, install, open, "Install Ubuntu", "Start Desktop".** No root, no Termux, no
commands. It builds on [NON_ROOT_AUDIT.md](NON_ROOT_AUDIT.md) and replaces its idea of keeping the
Termux runtime beside Ubuntu.

## Decisions

| Subject | Decision | Reason |
|---|---|---|
| Linux | Ubuntu 24.04 in PRoot, the only runtime | One path that can be tested completely |
| Root | All code that knows `su`, chroot or mounts is deleted | Required |
| Termux runtime of 2.x | Deleted too. Its files stay on the phone and can be brought over | Two runtimes meant two sets of defects, 30 MB more in the APK, and path tricks in foreign programs |
| Kali | Not offered any more | It needed root, and its image has no signature that could be checked |
| PRoot | Termux's fork with talloc, built from vendored C source, shipped as native libraries | Answers the system calls that Android forbids. Third-party C, named as such |
| Data | New folder `files/ubuntu`. Nothing that exists is renamed, overwritten or deleted | Data safety |
| Icons | `elementary-xfce` (14 MB) instead of Papirus (200 MB, 114,000 files) | Setup time under PRoot |
| Signing | Test builds only, no release | No phone, no release key |

## What goes, what stays

| Crate | 3.0 |
|---|---|
| `helper`, `hook`, `shim-close-range` | Deleted: root, path redirection, and a problem that PRoot solves |
| `linux` | New `proot`, `legacy`; `rootfs`, `snapshot`, `aside`, desktop profiles stay; `chroot`, `bootstrap`, `relocate`, `elf`, `dpkg_shim`, `debian`, `menu_bridge` are deleted |
| `runtime` | `ubuntu` replaces `chroot` and `native` |
| `security` | `su` is deleted |
| `process`, `package-manager`, `x11`, `display`, `glue`, `android`, `ui`, `gpu`, `config`, `core` | Stay, without what only served root or Termux |

## Old installations

| Found | What the app does |
|---|---|
| Ubuntu installed with root (`files/rootfs`) | Belongs to root, so it is left alone. Offered: restore a snapshot of it; copy what can be read of its home folder |
| Termux runtime (`files/usr`, `files/home`) | Belongs to the app. Offered: copy the home folder into Ubuntu. Afterwards, on request and after a question, delete the old system |
| Snapshots of 1.3.1 to 2.1.1 | Can be restored: from root's Ubuntu into the home folder, from Termux into a folder of its own |

## Phases and their proof

| Phase | Content | Proof |
|---|---|---|
| 0 | Audit | This document |
| 1 | PRoot | Ubuntu on a real ARM64 kernel with Android 9's C library and system call filter, user 10123, no capability |
| 2 to 4 | Runtime manager, removal of root, Ubuntu | Tests with real Ubuntu and real PRoot on PC and ARM64 |
| 5 | Installation | Fresh installs, cut off at different points, full storage, damaged image |
| 6 | Four desktops | Real start, windows, typing, restart |
| 7 | Display, input, clipboard | X server on the PC; Android parts only by simulation |
| 8 | Graphics, sound | Software rendering tested; hardware needs a phone |
| 9 | Packages, Node.js, compilers | Real packages |
| 10 | Migration, recovery | Real data of 2.0.0, data shaped like 1.3.1, killed sessions |
| 11 to 14 | Security, interface, speed, regression | Tests, screenshots, measurements |
| 15 | Phone | **Blocked here** |
