# Release compliance

Work needed before an APK can be distributed. This is not legal advice.

## Bundled binaries

| File | SHA-256 |
|---|---|
| `vendor/arm64-v8a/libXlorie.so` | `36dad3cb3637e8d33d5deb26c4d8805582884b45cc1db3aff2cbc5f9fd2651a6` |
| `assets/bootstrap-aarch64.zip` | `b6706d470a3e3fcf7cd5c056757c25abd0f61687a40f90ce809289efcc6969fd` |

Both are identical to the files in DroidDesk 1.3.1. Change this table with the files.

## Provenance of libXlorie.so

The file names NDK r28c as its compiler. Its registered functions, their signatures and the
class names it looks up match Termux:X11 near commit
[`4d5af156`](https://github.com/termux/termux-x11/commit/4d5af1563678db9790195fb2b6aa52db0071ea34)
of 27 May 2026. This is an inference from comparing the binary with the source, **not a build
record**: local changes cannot be excluded. Whoever built it should record the commit and any
patches, or the library should be built again.

## Open before a public release

- [ ] Record or rebuild `libXlorie.so` with its exact source, submodules and patches. GPL-3.0
      requires offering this source.
- [ ] Publish a list of the bootstrap's packages with versions and sources. Better: build it for
      `com.orailnoor.droiddesk`, which would also remove the need for `hook`.
- [ ] Confirm that bundling the wallpaper fits the Pexels License, or replace it.
- [ ] Publish the matching source archive next to the APK.
- [ ] Have a maintainer or lawyer review this list.

## Done

- [x] GPL-3.0 license, notices and attribution
- [x] In-app legal screen with all texts
- [x] Libraries of unknown origin removed (`libtalloc.so`, `libandroid-shmem.so`)
- [x] License list of all Rust libraries, generated from `Cargo.lock`
- [x] Source and build of every other native file is in this repository
