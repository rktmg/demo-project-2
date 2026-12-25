# Building

On Linux. Other systems should work for the APK but have not been tried.

## Requirements

- Rust 1.95 or later with `rustup`:
  `rustup target add aarch64-linux-android && rustup component add rust-src`
- Android NDK r27 or later, with `ANDROID_NDK_HOME` pointing to it

The NDK's Clang also compiles PRoot from `vendor/proot`. Java, Gradle, the Android SDK, Flutter, Make and
CMake are not needed.

## Build

```sh
export ANDROID_NDK_HOME=/path/to/ndk
cargo xtask apk
```

The result is `target/droiddesk.apk`, signed with a development key that is created on first
use in `target/dev-key`. Android only updates an app with the same key, so keep the file. **Do not
uninstall an existing DroidDesk to make room for your build: that deletes its Linux system and all
files in it.** Use another phone or an emulator for tests.

| Command | Result |
|---|---|
| `cargo xtask apk --key key.pem --cert cert.pem --out FILE` | APK with your key |
| `cargo xtask host-tools` | `target/host-tools`: PRoot and the program inside Ubuntu for this computer, for tests |
| `cargo xtask shims` | Only the program inside Ubuntu |
| `cargo xtask licenses` | Updates the list of library licenses |
| `cargo xtask api android.jar` | Compares every Android name with a version of Android, see [TESTING.md](TESTING.md) |

`cargo xtask shims`, which `apk` includes, compiles Rust's `core` with the `-Zbuild-std` option.
`xtask` sets `RUSTC_BOOTSTRAP=1` for this step, so a stable toolchain works.

## Reproducing

Versions are fixed by `Cargo.lock`, build paths are removed from the libraries, and all times in
the APK are constant. On the machine that made the test APK, two builds in different folders with the
same RSA key were identical byte for byte. The development key uses ECDSA, whose signatures
contain randomness. Builds on different machines have not been compared yet.

### Without internet, from the source archives

1. Unpack DroidDesk's source and the archive of `cargo xtask sources`.
2. Add the lines of `rust-crates/config.toml` to the end of `DroidDesk/.cargo/config.toml`, which must keep its own,
   and write the path of the folder `rust-crates` into them.
3. `CARGO_NET_OFFLINE=true cargo xtask apk`

Set `DROIDDESK_BUILD_STD=1` if the APK to compare with was built so. On 26 December 2026 this ran in a new folder,
with an empty `CARGO_HOME` and without a network. All 11 files of the APK were identical to those of the
ordinary build.

## How the published test APK was built

Google's servers were not reachable from the machine that made it, so it was **not** built with
the NDK. Clang 18 and LLD linked it against stub libraries generated from the public symbol lists
in the Android source code (API 28), with Rust 1.97.0 and `DROIDDESK_BUILD_STD=1`, which compiles
the standard library from source. The route with the NDK described above is prepared in
`xtask` but has not been tried.

Any other toolchain can be used the same way: if `CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER` is
set, `xtask` leaves compiler and linker alone.
