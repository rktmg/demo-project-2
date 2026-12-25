# PRoot and talloc

DroidDesk starts Ubuntu with PRoot. Both are C programs of other people. They are compiled from the
source in this repository by `cargo xtask apk`, without changes. They are not part of the Rust code.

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

`vendor/proot` holds the folder `src` and the license of PRoot, unchanged. Its documentation, tests
and files for contributors are left out. `vendor/talloc` holds `talloc.c` and `talloc.h`, unchanged.
`vendor/talloc/replace.h` was written for DroidDesk (GPL-3.0-only) and stands in for a header of
Samba.

`xtask/src/proot.rs` compiles them. In the app they are the files `libproot.so` and
`libproot-loader.so`; Android unpacks only files with such names. To use a changed PRoot, change the
source here and build the app again.

A test compares the files with this checksum, which is that of the sorted list of their checksums
(`find vendor/proot/src vendor/talloc/talloc.? -type f | LC_ALL=C sort | xargs sha256sum | sha256sum`):
`8d796993160ad738e1ca9ec6e247eb51596860c6a27d4e6c8831d9beb0318f2b`
