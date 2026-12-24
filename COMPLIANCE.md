# Release compliance

What the licenses of the bundled files ask for, and how it is met. This is not legal advice.

## Bundled files that are not built from this repository

| File | SHA-256 | Origin |
|---|---|---|
| `vendor/arm64-v8a/libXlorie.so` | `36dad3cb3637e8d33d5deb26c4d8805582884b45cc1db3aff2cbc5f9fd2651a6` | Termux:X11, commit `455aeee7` with one local change |
| `assets/bootstrap-aarch64.zip` | `b6706d470a3e3fcf7cd5c056757c25abd0f61687a40f90ce809289efcc6969fd` | Termux, release `bootstrap-2026.07.12-r1+apt.android-7`, unmodified |
| `assets/sunset-wave-wallpaper.jpg` | `4c87bdbaf6fa4c1a19043e9959dcdf834c60004ee5c511d96df2932cc805a0be` | Pexels photo 29612109 by Steve A Johnson, resized |

All are identical to the files in DroidDesk 1.3.1. A test compares this table with the files.

## Obligations

| Part | License | What it asks for | Where it is met |
|---|---|---|---|
| DroidDesk | GPL-3.0-only | License text, notices, source of the exact version, build instructions | `LICENSE`, `NOTICE.md`, this repository, `docs/BUILDING.md`; About screen in the app |
| `libXlorie.so` | GPL-3.0 | The same, including the local change | `vendor/libXlorie/README.md` with commit, submodules, patch and commands; About screen |
| Libraries inside it | MIT, BSD and similar | Copyright notices and license texts | `LICENSES/XLORIE.txt`; About screen |
| Input code from Chromium | BSD-3-Clause | Notice and disclaimer | `THIRD_PARTY_NOTICES.md`; About screen |
| 79 packages of the bootstrap | GPL-2.0, GPL-3.0, LGPL and others | License texts and corresponding source | Texts are in the archive itself. `LICENSES/BOOTSTRAP.txt` names the recipe and the source archive with checksum for each version; About screen |
| Rust libraries, fonts | MIT, Apache-2.0, OFL and others | Notices and texts | `LICENSES/RUST-CRATES.txt`; About screen |
| Wallpaper | Pexels License | No sale or redistribution of the picture itself on photo or wallpaper platforms. Changes and use in apps are allowed; no attribution needed | Not a free license in the sense of the GPL, but the picture is a separate file. Stores that only take free artwork, such as F-Droid, will want another one |

GPL-3.0 section 6 (d) allows pointing to a server run by someone else for the source, as long as
it stays available. If a listed source disappears, the project has to provide it.

## To do for every release

- [ ] Publish the source archive of the exact version next to the APK.
- [ ] Sign with the project's own key. Users can only update from 1.3.1 with that key.
- [ ] Check that the links in `vendor/libXlorie/README.md` and `LICENSES/BOOTSTRAP.txt` work.

## Still open

- [ ] **Safety copy of the sources.** The project does not host copies of the sources of
      `libXlorie.so` and the bootstrap yet. Uploading them next to the APK makes it independent of
      other servers. The machine used here could not reach several of them.
- [ ] **Build `libXlorie.so` from its source** with the NDK. Its origin was proven by comparison,
      not by building it again. An own build would end any doubt.
- [ ] Have a maintainer or lawyer review this file.

## Done

- [x] GPL-3.0 license, notices and attribution
- [x] In-app legal screen with all texts
- [x] Exact source, version, local change and licenses of `libXlorie.so`
- [x] Exact release, versions, licenses and sources of the bootstrap
- [x] Author and license of the wallpaper
- [x] Libraries of unknown origin removed (`libtalloc.so`, `libandroid-shmem.so`)
- [x] License list of all Rust libraries, generated from `Cargo.lock`
- [x] Source and build of every other native file is in this repository
