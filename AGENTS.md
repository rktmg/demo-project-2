# Working on DroidDesk

For people and for programs that change this repository. How it is built is in
[docs/BUILDING.md](docs/BUILDING.md), how it fits together in
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), how it is tested in [docs/TESTING.md](docs/TESTING.md).

## Rules

1. **The user's Linux system is the user's.** No code path may delete, replace or format it, or a
   home folder, without a question that names the consequence and a yes to it. Move aside, work in a
   new folder, rename at the end.
2. **A result is what the system says, not what was hoped.** Read the package database, the process
   list or the file afterwards. An operation that is incomplete is an error.
3. **Never kill `dpkg` or `apt`.** Ask apt to stop, and wait. See `process/src/gentle.rs`.
4. **Other apps are strangers.** Only `MainActivity` is exported, and it does no more than show the
   app. Nothing from an intent, a file name, a package list or a download is trusted unchecked.
5. **No root.** Nothing may call `su`, change the root folder, mount, or expect a privilege. If something
   works only with root, it is a missing feature. What looks like root inside Ubuntu is PRoot's
   pretence.
6. **Application code is Rust.** No Java, Kotlin, C or shell sources. The bundled third-party
   programs in `vendor` are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and are not claimed as ours.
7. **Keys.** The release key is not in this repository and is never created, replaced or printed by a
   tool. `target/dev-key` is for tests only.
8. **Say what was tested where.** A phone, an emulator, a PC and a unit test are different things.

## Before a commit

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
```

A fix comes with a test that fails without it. Do not weaken a test to make it pass; if it demanded
the wrong thing, say so in the commit. Changes to setup, snapshots, packages or sessions also need a
run with a real Ubuntu, as an ordinary user; see "With a real Ubuntu" in [docs/TESTING.md](docs/TESTING.md).

Never uninstall a DroidDesk that somebody uses: Android deletes the Linux system with it.
