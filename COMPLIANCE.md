# Release compliance

What the licenses of the bundled files ask for, and how it is met. This is not legal advice.

## Bundled files that are not built from this repository

| File | SHA-256 | Origin |
|---|---|---|
| `vendor/arm64-v8a/libXlorie.so` | `36dad3cb3637e8d33d5deb26c4d8805582884b45cc1db3aff2cbc5f9fd2651a6` | Termux:X11, commit `455aeee7`, with one text in the finished file changed |
| `vendor/turnip/libvulkan_freedreno.so` | `4f921fe517e4026162ed9d4c3014debfecf5c96eff2e94cdf051ec9b223163c0` | Mesa 25.2.8, built for this project from unchanged source |
| `assets/sunset-wave-wallpaper.jpg` | `4c87bdbaf6fa4c1a19043e9959dcdf834c60004ee5c511d96df2932cc805a0be` | Pexels photo 29612109 by Steve A Johnson, resized |

The X server and the picture are identical to the files in DroidDesk 1.3.1. A test compares this table
with the files. PRoot and talloc are compiled from `vendor` with every build; a test compares their
sources with the checksum in `vendor/proot/README.md`.

## Does the source give the file?

| File in the APK | From the published source |
|---|---|
| `libproot.so`, `libproot-loader.so`, `libdroiddesk_launch.so` | Identical byte for byte, built without internet |
| `libdroiddesk.so`, `classes.dex`, resources | Identical byte for byte, built without internet |
| `libvulkan_freedreno.so` | Identical byte for byte, with the steps in `vendor/turnip/README.md` |
| `libXlorie.so` | **Not identical**: built with another compiler. Same functions and texts |

All of it on one computer. The exact compiler for DroidDesk's own part is in `docs/BUILDING.md`.

The source archive holds what is listed in `vendor/sources.txt` and the Rust libraries of `Cargo.lock`.
Compilers, Android's NDK and Rust's standard library are not in it. Make it with `DROIDDESK_BUILD_STD=1` to
include the libraries that the standard library needs.

## The Git history holds more than the release

Publishing the repository also publishes every old file in it. `assets/bootstrap-aarch64.zip` (31 MB) is a set
of Termux's programs under several licenses, the GPL among them, which DroidDesk up to 2.1.1 shipped. Neither
this repository nor the source archive has their source. Removing the file means rewriting the history, which
was not done. Keeping the repository private avoids handing it on.

## Obligations

| Part | License | What it asks for | Where it is met |
|---|---|---|---|
| DroidDesk | GPL-3.0-only | License text, notices, source of the exact version, build instructions | `LICENSE`, `NOTICE.md`, this repository, `docs/BUILDING.md`; About screen in the app |
| `libXlorie.so` | GPL-3.0 | The same, including the local change | `vendor/libXlorie/README.md` with commit, submodules, patch and commands; About screen |
| Libraries inside it | MIT, BSD and similar | Copyright notices and license texts | `LICENSES/XLORIE.txt`; About screen |
| Input code from Chromium | BSD-3-Clause | Notice and disclaimer | `THIRD_PARTY_NOTICES.md`; About screen |
| PRoot | GPL-2.0-or-later | License text, source of the exact version, note of changes | `vendor/proot` with `droiddesk.patch`, `LICENSES/GPL-2.0.txt`; About screen |
| talloc, linked into PRoot | LGPL-3.0-or-later | License texts, source, a way to use a changed version | `vendor/talloc`, `LICENSES/LGPL-3.0.txt`; everything around it is here as source and built with one command |
| Turnip driver of Mesa | MIT, BSD, Apache-2.0 and similar | Copyright notices and license text | `LICENSES/MESA.txt`; About screen |
| Rust libraries, fonts | MIT, Apache-2.0, OFL and others | Notices and texts | `LICENSES/RUST-CRATES.txt`; About screen |
| Wallpaper | Pexels License | No sale or redistribution of the picture itself on photo or wallpaper platforms. Changes and use in apps are allowed; no attribution needed | Not a free license in the sense of the GPL, but the picture is a separate file. Stores that only take free artwork, such as F-Droid, will want another one |

GPL-3.0 section 6 (d) allows pointing to a server run by someone else for the source, as long as
it stays available. DroidDesk does not rely on that: `cargo xtask sources` collects the source of
everything in the APK that is not in this repository into one archive for the release page.
`vendor/sources.txt` lists the commits and checksums; Git and SHA-256 check each one.

## To do for every release

- [ ] Publish next to the APK: the source archive of the exact version **and** the archive that
      `cargo xtask sources` writes. No APK without both.
- [ ] Sign with the project's own key. Users can only update from 1.3.1 with that key.

## Still open

- [ ] **Upload the archive of third-party sources** with the release. It exists and was checked, but only
      the owner can publish it.
- [ ] **`libXlorie.so` was not rebuilt byte for byte.** Everything points to Termux:X11's own GitHub Actions
      and to commit `455aeee7`, see `vendor/libXlorie/README.md`. The original download is no longer offered
      and could not be compared. To remove the doubt, build the library with NDK r28c and ship that build.
- [ ] **The old Termux bootstrap in the Git history** has no source beside it, see above. Before the repository
      stays public: keep it private, or publish a history without that file.
- [ ] Have a maintainer or lawyer review this file. Nothing here claims that every obligation is met.

## Done

- [x] GPL-3.0 license, notices and attribution
- [x] In-app legal screen with all texts
- [x] Exact source, version, local change and licenses of `libXlorie.so`
- [x] `libXlorie.so` built from the listed source: same functions, same texts, runs a desktop
- [x] Origin of `libXlorie.so`: two versions in DroidDesk's history differ in one text and nothing else
- [x] The whole APK built from the two source archives without internet: all 11 files identical, with the two
      bundled libraries taken as they are
- [x] Turnip driver built from the archived source: **identical byte for byte**
- [x] Archive of all third-party sources; every commit and checksum matches
- [x] Notices compared line by line with the sources of the X server, Mesa, PRoot and talloc. 25 texts of
      the X.Org libraries and the BSD and Apache parts of Mesa were missing and were added
- [x] Source of PRoot and talloc in the repository, compiled with every build
- [x] Author and license of the wallpaper
- [x] Libraries of unknown origin removed (`libtalloc.so`, `libandroid-shmem.so`)
- [x] License list of all Rust libraries, generated from `Cargo.lock` and from the standard library
- [x] Source and build of every other native file is in this repository, or named with commands
