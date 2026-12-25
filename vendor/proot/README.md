# PRoot and talloc

DroidDesk starts Ubuntu with PRoot. Both are C programs of other people. They are compiled from the
source in this repository by `cargo xtask apk`, with one change that is described below. They are not
part of the Rust code.

| | |
|---|---|
| PRoot | version 5.1.107 of the Termux project, <https://github.com/termux/proot> |
| Archive | `https://github.com/termux/proot/archive/master.tar.gz`, fetched on 2026-12-25 |
| SHA-256 of the archive | `f5d6c3bf9ad93e575f5854e0a367201be1207fee15b0997df0776b2acf45bbea` |
| Copyright | 2015 STMicroelectronics, the PRoot and Termux developers |
| License | GPL-2.0-or-later, see `COPYING` |
| talloc | version 2.4.2, <https://talloc.samba.org> |
| Archive | `talloc_2.4.2.orig.tar.gz` of the Ubuntu archive |
| SHA-256 of the archive | `85ecf9e465e20f98f9950a52e9a411e14320bc555fa257d87697b7e7a9b1d8a6` |
| Copyright | 2004-2023 Andrew Tridgell, Stefan Metzmacher and the Samba team |
| License | LGPL-3.0-or-later, see `LICENSES/LGPL-3.0.txt` |

`vendor/proot` holds the folder `src` and the license of PRoot. Its documentation, tests and files for
contributors are left out. `vendor/talloc` holds `talloc.c` and `talloc.h`, unchanged.
`vendor/talloc/replace.h` was written for DroidDesk (GPL-3.0-only) and stands in for a header of
Samba.

`xtask/src/proot.rs` compiles them. In the app they are the files `libproot.so` and
`libproot-loader.so`; Android unpacks only files with such names. To use a changed PRoot, change the
source here and build the app again.

A test compares the files with this checksum, which is that of the sorted list of their checksums
(`find vendor/proot/src vendor/talloc/talloc.? -type f | LC_ALL=C sort | xargs sha256sum | sha256sum`):
`a7c8ce6748adea44c43db1ab6b8d5b0bd43c443ee9400e3918289ca738b31524`

## The changes

`droiddesk.patch` beside this file is the whole difference to the archive, made on 25 December 2026
(GPL-2.0-or-later like the files).

**`src/extension/link2symlink/link2symlink.c`: names of links.**

Android lets no app create hard links, so PRoot imitates them. The number of links is a part of the
real file's name, and that name changes with it. A program with several threads that removes one name
and uses another at the same moment was told that the file does not exist. `npm install` failed that
way almost every time. The old name now stays for half a second as a link to the new one, both are
exchanged in one step, and a thread that is on its way to the file gets a millisecond to arrive.

**`src/tracee/statx.c`: complete answers.** Android 9 forbids `statx`, so PRoot answers it. It filled in
only the fields a program asked for. Linux fills in all basic ones, and programs count on that:
`stat -c %F` called every file empty. PRoot now does the same as Linux.
