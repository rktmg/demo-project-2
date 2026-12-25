# DroidDesk 2.1.0: release audit

25 December 2026. Source HEAD `132cdf3`, APK SHA-256 `67e9c81c…2a47313b`. No file of the project was changed.

## State after the fixes: 2.1.1

**2. RELEASE CANDIDATE — DEVICE TESTING REQUIRED**

All blockers that can be fixed in the code are fixed: B1 to B5, and B8, which this audit had missed.
**Two remain that nobody can fix here: B6, no test on a phone, and B7, the release key.** No release
APK was made.

The same 72 tests, judged anew. Details of each fix are at the end of this document.

| Status | 2.1.0 | 2.1.1 | Which ones in 2.1.1 |
|---|---|---|---|
| PASS | 29 | 47 | |
| PARTIAL | 10 | 9 | NAT-01, NAT-03, NODE-07, ROOT-15, UPG-02, SEC-03, SEC-04, LIC-02, LIC-04 |
| FAIL | 15 | 0 | |
| BLOCKED | 14 | 14 | All need a phone, the release key, GitHub or servers that cannot be reached here |
| NOT TESTED | 4 | 2 | UPG-04, REL-03 |

| ID | Now | What was done on 2.1.1 | Evidence |
|---|---|---|---|
| AUT-01 | PASS | 229 tests passed, 0 failed; 8 need root or files and were run by hand | check_final.log |
| AUT-02, AUT-03 | PASS | Clippy for PC, Android and both shims, `cargo fmt --check`: clean | check_final.log |
| AUT-04 | PASS | `cargo audit`: nothing in 269 libraries | cargo-audit.log |
| AUT-06 | PASS | The three places that could hang read the notice first | `chroot_e2e.rs`, `native_e2e.rs` |
| AUT-07 | PASS | 300 screens: 24 threads, 8 files, memory levels off as in 2.1.0 | jvm_cycle.log |
| AND-01 | PASS | 326 names, API 28 and 37 | shell output |
| AND-03 | PASS | Foreign intents ignored. **Simulation** | B5_final.log |
| AND-04 | PASS | Permission removed | manifest test |
| ROOT-01 | PASS | ARM64 emulation from an empty root folder, with 63 updates. The test computer restarted near the end, in the middle of a removal; the whole test was then run again in the interrupted system and passed | rooted_arm64_part1.log, rooted_arm64.log |
| ROOT-02, ROOT-03 | PASS | App killed in the download and during the installation; resumed at byte 9,437,184; finished with 366 packages | setup_interrupted.log |
| ROOT-04 | PASS | The old system stays; the user is asked | B1.log, safety_final.log |
| ROOT-05, ROOT-06 | PASS | Tools killed at 12 moments of an installation and 3 times during a replacement: all repaired | crash_final.log, upg_final.log |
| ROOT-07, ROOT-08 | PASS | Stop: 5 of 5 installations complete. Cancel: tells what happened, with two kinds of `su` | final_package_work.log |
| ROOT-09 | PASS | Error without a network | M2.log |
| ROOT-10 | PASS | Session found again, Stop leaves nothing | M1.log, safety_final.log |
| ROOT-11 | PASS | Refused by name | M4.log |
| ROOT-12 | PASS | Not repeated | probe_lifecycle_x86.log |
| ROOT-13 | PASS | Other packages work and are reported as such; "Update all" names the broken one | setup_interrupted.log |
| ROOT-14 | PASS | Refused before unpacking with both sizes; a storage that fills up is named and repaired | M5.log |
| ROOT-15 | PARTIAL | A way back for single packages while the server has the earlier version. No rollback of a whole update, as decided | M7.log |
| NAT-01 | PARTIAL | All four desktops passed again; their programs are stand-ins | native_final.log |
| DE-01 to DE-04 | PASS | As above, repeated: typing, file manager, turning, setting kept, nothing left | desktops.log |
| NODE-01 to NODE-06 | PASS | x86-64 and ARM64 emulation: install, project with `express`, worker, crypto, remove, install again, Node.js 22 and 16 beside it | node_x86.log, node_arm64.log |
| NODE-07 | PARTIAL | Upgrade and way back work. Ubuntu 24.04 has only one version, so the newer one was the same program with a higher number | node_x86.log, node_arm64.log |
| UPG-01 | PASS | Repeated with an installation made by 2.0.0 itself | upgrade_200.log |
| UPG-02 | PARTIAL | Files untouched, owners can be repaired. The data has the shape of 1.3.1, it is not from a phone | migration.log, m8.log |
| UPG-05 | PASS | Names, rights, owners, times, hard links and symbolic links come back | B2.log, safety_final.log |
| UPG-06 | PASS | Not repeated; the code is unchanged | probe_diskfull.log |
| SEC-03 | PARTIAL | Signature needed for Ubuntu; its real file and Kali are open | m7.log |
| LIC-01 | PASS | The test build was made again from the source archive in another folder; all 12 entries are identical, only the signature differs | repro.log |
| REL-01, REL-02 | PASS, BLOCKED | Test build 20101 / 2.1.1, arm64, valid v2 signature of the **development key**; one changed byte is refused | apk.log |

Tests that are not in this list were not affected and keep their result.

Documents: [device tests](DEVICE_TEST_RESULTS.md), [upgrades](UPGRADE_COMPATIBILITY.md),
[security](SECURITY_REVIEW.md), [release checklist](RELEASE_CHECKLIST.md).

---

**Everything from here to "Fixes after the audit" describes 2.1.0 and is unchanged.**

## Decision for 2.1.0

**3. NOT READY — CRITICAL BLOCKERS REMAIN**

Five defects can lose data, damage the package system or let other apps misuse DroidDesk. In addition nothing has ever run on a phone, and the release key is not available here.

| Status | Tests |
|---|---|
| PASS | 29 |
| PARTIAL | 10 |
| FAIL | 15 |
| BLOCKED | 14 |
| NOT TESTED | 4 |
| Total | 72 |

## How to read the results

| Environment | Meaning |
|---|---|
| Real device | None. No test in this report ran on a phone |
| Real ARM64 | None. No ARM64 machine was available |
| Emulator | QEMU runs the ARM64 programs with Android 9's C library. No Android framework, no Android emulator |
| Host simulation | The app's engine on x86-64 Linux with a real Ubuntu, real apt and dpkg; or the Android code in a Java machine with stand-in classes. **No proof for a phone** |
| Unit tested only | Covered by `cargo test` alone |
| Static check | Reading or comparing files |

## Critical blockers

| No. | Defect | Evidence | Proposed fix | Files |
|---|---|---|---|---|
| B1 | **Setup can delete an existing Linux.** If the app cannot look into the root folder, it believes nothing is installed. Setup then replaces the folder with all user files | ROOT-04 | Ask the root helper whether a system exists. Never delete a folder that is not empty: move it aside under a new name and tell the user | `linux/src/rootfs.rs`, `helper/src/root.rs`, `runtime/src/chroot.rs`, `runtime/src/engine.rs`, `ui/src/screens/setup.rs` |
| B2 | **Restoring a snapshot loses files.** Files with names that are not UTF-8, and files that cannot be read, are left out with a line in the log; restore then deletes the originals. Permissions are lost too | UPG-05 | Store such names; stop with an error if a file cannot be saved; keep folder modes, owner and times; keep the previous home until the user removes it | `linux/src/snapshot.rs`, `runtime/src/engine.rs` |
| B3 | **Stop kills a running package operation** in rooted mode | ROOT-07 | Do not end apt and dpkg with the session; let the operation finish first | `helper/src/root.rs`, `process/src/tree.rs`, `runtime/src/engine.rs` |
| B4 | **An interrupted upgrade is never repaired, and the app reports success** | ROOT-06 | Find packages marked `reinstreq` and reinstall them. This repaired every case by hand. Report success only if the database is clean | `package-manager/src/lib.rs`, `package-manager/src/status.rs` |
| B5 | **Any app on the phone can make DroidDesk start an intent of its choice**, including screens that are closed to others | AND-03 | Accept the answer only with a random token of the running installation, and only for Android's installer | `android/src/installer.rs`, `android/src/entry.rs` |
| B6 | **Nothing has run on a phone** | AND-05 to AND-10 | Device checklist on a rooted and a non-rooted ARM64 phone | none; needs hardware |
| B7 | **Signed with the development key** | REL-02 | The owner of the key signs. No key is created or replaced | none |

## Other defects

| No. | Weight | Defect | Evidence | Proposed fix | Files |
|---|---|---|---|---|---|
| M1 | High | After Android ends the app, the rooted desktop runs on unseen, and the next start kills it | ROOT-10 | Find the running session at start and take it over, or offer to stop it | `runtime/src/chroot.rs`, `runtime/src/engine.rs`, `helper/src/root.rs` |
| M2 | High | Update without a network reports success | ROOT-09 | `APT::Update::Error-Mode=any`, and show the error | `package-manager/src/lib.rs` |
| M3 | High | Cancel does not stop a rooted operation but says so. Time limits have the same flaw | ROOT-08 | Stop through the root helper between packages, and report what really happened | `helper/src/root.rs`, `runtime/src/chroot.rs`, `process/src/lib.rs` |
| M4 | Medium | Installing a conflicting package removes a protected one | ROOT-11 | Simulate installations and upgrades as removals already are | `package-manager/src/lib.rs` |
| M5 | Medium | Full storage: no check beforehand, and the message hides the reason | ROOT-14 | Compare free space with what apt needs; recognise "No space left" | `package-manager/src/lib.rs`, `runtime/src/storage.rs`, `runtime/src/engine.rs` |
| M6 | Medium | Limits of 90 to 120 s for apt and dpkg. Reading the lists took 62 to 111 s in emulation | ROOT-01 | Limit silence, not the total time | `package-manager/src/lib.rs`, `process/src/lib.rs` |
| M7 | Medium | No rollback of packages | ROOT-15 | Needs your decision: a full copy needs 1.6 to 2.3 GB. Cheaper: record versions and offer the old ones while the server has them | `package-manager`, `linux/src/snapshot.rs` |
| M8 | Medium | `zip` 2.6.1 has six advisories, none of them in functions used here | AUT-04 | Update to 9.0.5 or later; add `cargo audit` to CI | `Cargo.toml`, `Cargo.lock`, `ci.yml` |
| M9 | Medium | `cargo fmt` fails, CI does not check it | AUT-03 | `cargo fmt`, alone in one commit | all `.rs` files, `ci.yml` |
| m1 | Low | One package that cannot be configured makes every action look failed | ROOT-13 | Judge the requested package, warn about the other | `package-manager/src/lib.rs` |
| m2 | Low | Storage permission declared, never requested | AND-04 | Request it, or remove it | `xtask/src/main.rs`, `android/src/entry.rs` |
| m3 | Low | If root is refused at the moment of setup, the non-root system is installed without a word (read in the code, not run) | `engine.rs:280` | Show an error | `runtime/src/engine.rs` |
| m4 | Low | The answer of Android's installer is ignored if the main screen was closed meanwhile (read in the code, not run) | `entry.rs:264` | Handle it in `onCreate` too | `android/src/entry.rs` |
| m5 | Low | The rooted test hangs instead of failing | AUT-06 | Read the notice before the comparison | `runtime/tests/chroot_e2e.rs` |
| m6 | Low | `AGENTS.md` missing; `BUILDING.md` advises to uninstall, which deletes the Linux files | REP-02 | Write one; change the advice | `AGENTS.md`, `docs/BUILDING.md` |
| m7 | Low | The publisher's signature of the system image is not checked | SEC-03 | Check it with a built-in key | `runtime/src/chroot.rs`, `security` |
| m8 | Low | After an upgrade from 1.3.1 rooted, system files still belong to the app and `su`, `passwd` lack their special rights | UPG-02 | Offer a repair; do not change it silently | `linux/src/rootfs.rs` |

## Missing evidence

- Everything on real hardware: B6, all entries marked BLOCKED in phase 3.
- Real Termux desktops, the real Kali image and Android's update installer. The servers cannot be reached from this machine, or a phone is needed.
- An old non-root installation, for the upgrade from 1.3.1 and 2.0.0.
- `libXlorie.so` built from its source with the NDK.
- Tests in the project for: interruption, rollback, full storage, offline updates, session after process death. The probes of this audit show the way but are not part of the project.

## Interrupted check

NODE-04 and NODE-06: the first ARM64 run was slowed by emulation and exceeded its time. The second attempt was refused by the permission check of this environment, so it was not repeated in any other way.

One ARM64 run was disturbed by a probe of this audit, which killed its `dpkg`. That run was discarded and repeated from an empty folder. It passed (ROOT-01).

## Phase 6: desktops

Environment: host simulation, x86-64, 2 processors, X server Xtigervnc with 1080x2160, real Ubuntu packages. Each desktop was started, a command was typed into its terminal with simulated keys, its file manager opened, the screen turned to 2160x1080, a setting changed, and the desktop stopped and started again. Evidence: `desk-*.log` and screenshots.

| ID | Desktop | Time to start | Memory (PSS) | Window after turning | Setting after restart | Processes left | Status |
|---|---|---|---|---|---|---|---|
| DE-01 | XFCE | 0.6 s | 141 MB | Maximized, follows | Kept | None | PASS |
| DE-02 | LXQt | 10.5 s first, 0.8 s later | 139 MB | 800x600 window stays | Kept | None | PASS |
| DE-03 | MATE | 13.6 s first, 0.8 s later | 168 MB | 800x550 window stays | Kept | None | PASS |
| DE-04 | KDE | 20.1 s first, 1.7 s later | 411 MB | 720x550 window stays | Kept | None | PASS |

DE-05, all four on a phone with touch, GPU and the real X server: **BLOCKED**, no device. The times and sizes above say nothing about a phone.

## All other tests

### Phase 1 and 2: repository and automated tests

| ID | Test | Environment | Procedure | Expected | Actual | Evidence | Status |
|---|---|---|---|---|---|---|---|
| REP-01 | Git state and delivered source | Static check | `git status`, `git fsck`, compare the zip with HEAD | Clean and identical | Clean, HEAD 132cdf3, zip identical. No remote, no tags | shell output | PASS |
| REP-02 | Required documents exist | Static check | Look for the files named in the request | All present | `AGENTS.md` does not exist, the other documents do | shell output | FAIL |
| REP-03 | TODO, FIXME, `todo!`, `unimplemented!` | Static check | Search all Rust files | None | None | shell output | PASS |
| REP-04 | Unsafe code is explained | Static check | Clippy denies `undocumented_unsafe_blocks`; count by file | Every block explained | 60 uses in 10 files (hook 23, shim-launch 11); Clippy accepts all | clippy.log | PASS |
| REP-05 | Panics outside tests | Static check | Search for `unwrap`, `expect`, `panic!` | None without a reason | One `expect` in `android/src/jvm.rs:79`, reached only after the context is set | shell output | PASS |
| AUT-01 | `cargo test --workspace --locked` | Unit tested only | Four runs from the delivered source | All pass | 184 passed, 0 failed, 1 ignored, four times | test.log | PASS |
| AUT-02 | Clippy, all targets and features, `-D warnings` | Static check | As requested, plus the Android target and both shims | No warnings | No warnings | clippy.log | PASS |
| AUT-03 | `cargo fmt --all -- --check` | Static check | As requested | No differences | Fails: 1,236 differences. The code was never formatted and CI does not check it | fmt.log | FAIL |
| AUT-04 | Known vulnerabilities | Static check | `cargo audit`, RustSec database of 24 December 2026 | None | 6 advisories, all in `zip` 2.6.1. The affected functions (`extract`, stream reader, AES) are not called here | cargo-audit.log | FAIL |
| AUT-05 | CI workflow | Static check | Run it on GitHub | Passes | Its commands pass here except the NDK route; the workflow itself never ran | ci.yml | BLOCKED |
| AUT-06 | Rooted integration test reports failures | Emulator (QEMU ARM64, Android 9 C library; no Android framework) | Let its update check fail | A failure message | It hangs: `chroot_e2e.rs:182` locks the same mutex twice. One disturbed run stood still for over 20 minutes | rooted_arm64_disturbed.log | FAIL |
| AUT-07 | Threads, files and memory of the main screen | Host simulation (Java stand-ins) | Create and destroy the activity 300 times | No growth | Threads 24 and files 8 throughout; memory levels off at 214 MB | probe_cycle.log | PASS |

### Phase 3: Android 9, API 28

| ID | Test | Environment | Procedure | Expected | Actual | Evidence | Status |
|---|---|---|---|---|---|---|---|
| AND-01 | Android names used through JNI | Static check | `cargo xtask api` with android.jar 28, 30, 31, 33 to 37 | All exist or are guarded | 324 names, no problem on any level | shell output | PASS |
| AND-02 | ARM64 programs run with Android 9's C library | Emulator (QEMU ARM64, Android 9 C library; no Android framework) | Helper, hook and test programs from the APK | They run | They run | native_arm64.log | PASS |
| AND-03 | Another app cannot misuse the exported screen | Host simulation (Java stand-ins) | Send `INSTALL_STATUS` with a foreign intent to `MainActivity` | Ignored | **DroidDesk starts the foreign intent under its own identity** | probe_intent.log, `installer.rs:129` | FAIL |
| AND-04 | Storage permission | Static check | Search for the runtime request | Requested, or not declared | Declared in the manifest, never requested, so `/sdcard` stays closed | main.rs:207 | FAIL |
| AND-05 | Start, foreground, background, recreation, configuration changes | Not tested | On a phone | Works | No phone, no emulator, no KVM here | none | BLOCKED |
| AND-06 | Process death and restoration on Android | Not tested | On a phone | Session is found again | Not device verified. The rooted part fails already on the PC, see ROOT-10 | none | BLOCKED |
| AND-07 | JNI loading, native crash handling, real `libXlorie.so` | Not tested | On a phone | Works | Not device verified | none | BLOCKED |
| AND-08 | Touch, keyboard, clipboard, rotation, scaling on Android | Not tested | On a phone | Works | Not device verified | none | BLOCKED |
| AND-09 | TalkBack | Not tested | On a phone | Usable | Not device verified. Unit tests check names, roles and actions | screen_reader.rs | BLOCKED |
| AND-10 | GPU and sound | Not tested | On a phone | Works | Not device verified. Rooted mode has software graphics and no sound by design | none | BLOCKED |

### Phase 4: rooted Ubuntu

| ID | Test | Environment | Procedure | Expected | Actual | Evidence | Status |
|---|---|---|---|---|---|---|---|
| ROOT-01 | Whole life cycle on ARM64: setup, XFCE, 63 updates, store, terminal, snapshot, second start | Emulator (QEMU ARM64, Android 9 C library; no Android framework) | `chroot_e2e` from an empty folder with the libraries of the APK | Passes | Passed in 1,985 s. A look into the running session is skipped, a limit of QEMU | rooted_arm64.log | PASS |
| ROOT-02 | Image download over HTTPS | Host simulation (x86-64, real Ubuntu packages) | Local TLS server; unknown certificate; app killed in mid-download | Refuse, then resume | Refused; continued at byte 32,505,856; setup finished in 77 s | probe_https.log | PASS |
| ROOT-03 | App killed while packages are being installed by the setup | Host simulation (x86-64, real Ubuntu packages) | `kill -9`, setup again | Finishes | Finished | probe_https.log | PASS |
| ROOT-04 | Setup never deletes an existing Linux | Host simulation (x86-64, real Ubuntu packages) | Root folder the app cannot look into (mode 0700), then press Setup | User files stay | **The whole Linux with the user's files was deleted and installed anew, without a question** | probe_https.log, `rootfs.rs:63`, `chroot.rs:138` | FAIL |
| ROOT-05 | Interrupted installation | Host simulation (x86-64, real Ubuntu packages) | `kill -9` of apt and dpkg at 12 moments, then install again in the app | Repaired | 12 of 12 repaired | probe_crash.log | PASS |
| ROOT-06 | Interrupted upgrade of an installed package | Host simulation (x86-64, real Ubuntu packages) | `kill -9` while dpkg replaces it, 3 times, then use the app | Repaired | **3 of 3 stay broken (`iHR`), and the app says "All packages updated"** | probe_interrupted_upgrade.log | FAIL |
| ROOT-07 | Stopping the desktop during a package operation | Host simulation (x86-64, real Ubuntu packages) | Press Stop while dpkg unpacks | Operation finishes, or stops cleanly | **dpkg is killed.** 2 of 7 runs left a package "in a mess"; one could not be repaired by the app, even online | probe_stop_during_install.log, probe_stoploop.log | FAIL |
| ROOT-08 | Cancelling a package operation | Host simulation (x86-64, real Ubuntu packages) | Cancel with a set-uid `su` and with a model of Magisk's | It stops, or says that it cannot | "Operation cancelled", but the package was installed completely, or dpkg went on in the background | probe_cancel.log | FAIL |
| ROOT-09 | Update without a network | Host simulation (x86-64, real Ubuntu packages) | Update All with no network | An error | **"All packages updated"**: `apt-get update` ends with 0 although nothing was fetched | probe_offline.log | FAIL |
| ROOT-10 | App dies while the desktop runs | Host simulation (x86-64, real Ubuntu packages) | `kill -9` the app, open again | Session is found again | Shows "Stopped" while Linux runs on; the next start fails and kills the session with all open documents | probe_death.log | FAIL |
| ROOT-11 | Protected packages | Host simulation (x86-64, real Ubuntu packages) | Remove `pulseaudio` and `xfce4-panel`; then install `pipewire-alsa` | Always refused | Direct removal refused. Installing a conflicting package removed `pulseaudio` without a word | probe_conflict.log | FAIL |
| ROOT-12 | User's own .deb with `dpkg -i` and `-r` | Host simulation (x86-64, real Ubuntu packages) | Build, install, run, remove | Works | Works | probe_lifecycle_x86.log | PASS |
| ROOT-13 | A package that can never be configured | Host simulation (x86-64, real Ubuntu packages) | postinst with exit 1, then use the store | Other packages still work | They are handled, but each action is reported as an error | probe_lifecycle_x86.log | PARTIAL |
| ROOT-14 | Full storage | Host simulation (x86-64, real Ubuntu packages) | 60 MB, 10 MB and 1 MB free; then space again | No damage, clear message, recovery | No loss, full recovery. The message never says that the storage is full, and nothing checks beforehand | probe_diskfull.log | PARTIAL |
| ROOT-15 | Rollback of a failed upgrade | Static check | Look for the function | Previous packages come back | Does not exist. Snapshots hold the home folder and a list of names only | `snapshot.rs` | FAIL |
| ROOT-16 | Reboot of the phone | Not tested | Restart a phone | Works | Mounts are private to each run, so nothing should remain; not device verified | none | BLOCKED |
| ROOT-17 | Real Kali image | Not tested | Download and install | Works | Server not reachable from here | none | BLOCKED |

### Phase 5: without root

| ID | Test | Environment | Procedure | Expected | Actual | Evidence | Status |
|---|---|---|---|---|---|---|---|
| NAT-01 | Bootstrap, packages, session, store, updates, terminal, removal, all four desktops | Emulator (QEMU ARM64, Android 9 C library; no Android framework) | `native_e2e` with the APK's libraries | Passes | Passed. The bootstrap is real; **the desktop packages are stand-ins** | native_arm64.log | PARTIAL |
| NAT-02 | Real desktops from Termux's repositories | Not tested | Install and start | Works | Servers not reachable from here | none | BLOCKED |
| NAT-03 | Node.js and npm without root | Emulator (QEMU ARM64, Android 9 C library; no Android framework) | Install with the store | Runs programs | Only the relocation of a stand-in package was run, no real Node.js | native_arm64.log | PARTIAL |
| NAT-04 | Android limits: W^X, SELinux, phantom process killer | Not tested | On a phone | Works | Not device verified. targetSdk 28 is chosen for this reason | none | BLOCKED |

### Phase 7: Node.js in Ubuntu

| ID | Test | Environment | Procedure | Expected | Actual | Evidence | Status |
|---|---|---|---|---|---|---|---|
| NODE-01 | Install, version, run, npm, remove, reinstall, project kept | Host simulation (x86-64, real Ubuntu packages) | Store and terminal | Works | Works: v18.19.1, npm 9.2.0 | probe_lifecycle_x86.log | PASS |
| NODE-02 | npm package from the registry | Host simulation (x86-64, real Ubuntu packages) | `npm install left-pad`, run it | Works | Works | probe_upg200.log | PASS |
| NODE-03 | Real ARM64 Node.js | Emulator (QEMU ARM64, Android 9 C library; no Android framework) | Install, version, worker thread, crypto, child process | Works | Works: v18.19.1, arm64 | node_arm64.log | PASS |
| NODE-04 | npm project on ARM64 | Emulator (QEMU ARM64, Android 9 C library; no Android framework) | `npm install express`, run a server | Works | npm gave up; its log shows network retries of 34 s under emulation. Not repeated, see "Interrupted check" | node_arm64.log | PARTIAL |
| NODE-05 | Newer version on ARM64 | Emulator (QEMU ARM64, Android 9 C library; no Android framework) | `node@22` from npm | Runs | v22.24.0 starts | node_arm64.log | PASS |
| NODE-06 | Older version, removal and reinstallation on ARM64 | Emulator (QEMU ARM64, Android 9 C library; no Android framework) | `node@16`, `apt-get remove`, install | Works | Not finished | none | NOT TESTED |
| NODE-07 | Upgrade and downgrade in the app | Static check | Look for the function | Offered | Ubuntu 24.04 has one version; the app offers no choice | `apt-cache madison` | NOT TESTED |

### Phase 8: data safety and upgrades

| ID | Test | Environment | Procedure | Expected | Actual | Evidence | Status |
|---|---|---|---|---|---|---|---|
| UPG-01 | 2.0.0 to 2.1.0, rooted | Host simulation (x86-64, real Ubuntu packages) | Installation made by 2.0.0 itself, with changed settings and a Node project; compare 179,249 entries | User data unchanged | Unchanged. Only two files with DroidDesk's own rules were updated | probe_upgrade_200_210.log | PASS |
| UPG-02 | 1.3.1 to 2.1.0, rooted | Host simulation (x86-64, real Ubuntu packages) | Data rebuilt in the shape 1.3.1 leaves; compare 179,246 entries | User data unchanged | Contents unchanged; own CSS and window rule kept; settings imported. Files that 1.3.1 unpacked still belong to the app | probe_upgrade_131.log | PARTIAL |
| UPG-03 | 1.3.1 to 2.1.0 on a phone | Not tested | Install over the published APK | Data stays | Needs the release key and a phone | none | BLOCKED |
| UPG-04 | Upgrades without root | Not tested | Old installation, new version | Data stays | No old non-root installation available here | none | NOT TESTED |
| UPG-05 | Snapshot and restore keep every file | Host simulation (x86-64, real Ubuntu packages) | File with a Latin-1 name, private folders, hard link, other owner | All as before | **The file with the Latin-1 name is lost for good.** `.ssh` and `.gnupg` become readable (0700 to 0755); owner, times, hard links lost | probe_snapshot.log, `snapshot.rs:115` | FAIL |
| UPG-06 | Settings file on a full disk | Host simulation (x86-64, real Ubuntu packages) | Fill the disk, change settings | Old file intact | Intact | probe_diskfull.log | PASS |

### Phase 9: security and licences

| ID | Test | Environment | Procedure | Expected | Actual | Evidence | Status |
|---|---|---|---|---|---|---|---|
| SEC-01 | Archives cannot escape | Unit tested only | `../`, absolute names, links, hard links | Refused | Refused | rootfs.rs, bootstrap.rs, security tests | PASS |
| SEC-02 | Commands given to root | Static check | Read every path to `su` | Fixed program, quoted arguments | Only the helper is started, every argument quoted. The terminal gives root by design in rooted mode | su.rs, chroot.rs | PASS |
| SEC-03 | Image authenticity | Static check | Follow the check | Signed by the publisher | SHA-256 from the same HTTPS server; the publisher's GPG signature is not checked | chroot.rs:424 | PARTIAL |
| SEC-04 | Update file is checked before installing | Unit tested only | Size, hash, package name, certificate | Refuse foreign files | Logic tested; never run on Android | update.rs, installer.rs | PARTIAL |
| LIC-01 | Source corresponds to the APK | Static check | Build from the delivered source, compare all 12 entries | Identical | Identical, apart from the signature | apk.log | PASS |
| LIC-02 | `libXlorie.so` | Static check | Compare with 1.3.1, documented commit and patch | Proven origin | Same file as in 1.3.1. It was not built from its source here | COMPLIANCE.md | PARTIAL |
| LIC-03 | Licence texts and notices | Static check | Files against the table; tests | Complete | No gap found. This is not legal advice | LICENSES/ | PASS |
| LIC-04 | Sources that the project must offer | Static check | Look for copies | Hosted by the project | Links to other servers only | COMPLIANCE.md | PARTIAL |

### Phase 10: release build

| ID | Test | Environment | Procedure | Expected | Actual | Evidence | Status |
|---|---|---|---|---|---|---|---|
| REL-01 | Package, version, architecture, API levels | Static check | `aapt`, `readelf` | com.orailnoor.droiddesk, 20100 / 2.1.0, arm64, 28 | As expected; libraries aligned for 16 KB pages | shell output | PASS |
| REL-02 | Signature | Static check | `apksigner verify` | Release key | Valid v2 signature of the **development key**. Cannot update 1.3.1 | shell output | BLOCKED |
| REL-03 | Release build and publication | Not tested | After all blockers | Done | Not started, as you asked | none | NOT TESTED |

## Proposed order

One defect at a time, each with a regression test that fails before the fix:

1. B1, B2: loss of user data
2. B3, B4, M3: package system
3. B5: foreign intents
4. M1, M2, M4, M5, M6
5. m5, M8, and the low ones
6. M9 last, alone in one commit, so that the other changes stay readable
7. Repeat all tests of this report, then write the five documents
8. Device tests and the release signature, which need you

Decisions needed: M7 (rollback) and m2 (request the storage permission or remove it).

## Fixes after the audit

The tables above, from "Decision for 2.1.0" on, stay as they were. This section records
each fix: cause, change, regression test and evidence. "Rooted PC" means the engine and helper on
x86-64 with a real Ubuntu, apt and dpkg. None of it is proof for a phone.

### B1. Setup deleted an existing Linux: fixed

- **Reproduced:** root folder with mode 0700, Setup pressed: the system and `thesis.txt` were gone.
- **Cause:** the app asked with its own user id whether `etc`, `usr` and `bin` exist. "I may not
  look" and "there is nothing" gave the same answer, and `rootfs::extract` deleted what was in its
  way. The bootstrap did the same when `bash` was missing, and so did the Debian container.
- **Change:** the helper answers as root (`inspect`). Nothing unpacks over an existing system any
  more; the functions refuse. If a system cannot be used, the app asks. On yes, the system is
  renamed, never deleted, and can be put back or deleted later in Storage, each after a question.
  The unused helper command `remove` is gone.
- **Changed test:** `extracts_and_configures` had expected that old content is replaced. That was
  the defect itself. It now starts from an empty folder; `an_existing_system_is_never_replaced`
  checks the opposite.
- **Regression tests:** `aside.rs` (3), `rootfs::an_existing_system_is_never_replaced`,
  `bootstrap::a_damaged_prefix_is_kept`, `debian::only_its_own_leftovers_are_removed`,
  `screens::setup_asks_before_it_begins_beside_an_old_system`, and on the rooted PC
  `chroot_safety::setup_never_replaces_an_existing_system`.
- **Evidence:** `fix/B1.log`. Damaged, closed, set aside, new system beside it, put back, other
  one deleted: the user's file was there at every step.

### B2. Restoring a snapshot lost files: fixed

- **Reproduced:** a file named `bad\xffname` and a set of permissions, snapshot, restore: the file
  was gone, `.ssh` was open to everybody, owner, times and hard links were lost.
- **Cause:** the ZIP writer took names as text and left out what did not fit, with a line in the
  log. Restore then deleted the originals. ZIP knows neither owners nor hard links.
- **Change:** snapshots are now `.tar.gz` files with a SHA-256 and the number of entries at the end.
  They keep names of any bytes, modes, owners, times, symbolic and hard links, pipes and empty
  folders. A file that cannot be read stops the backup with an error. A new snapshot is written to
  the disk, read again and checked, and only then gets its name. Restore checks the whole file
  first, unpacks beside the home folder and then exchanges the two. **The replaced files are kept**
  until the user deletes them, and can be put back. An exchange that was cut off is repaired at the
  next start.
- **Earlier snapshots** (`.zip` of 1.3.1, 2.0.0, 2.1.0) can still be restored, with their limits.
- **Not kept:** extended attributes, fractions of a second, sockets.
- **Replaced test:** `wrong_mode_or_damage_leaves_home_untouched` damaged one place and accepted
  either result. `any_damage_is_noticed_before_anything_changes` changes every byte and cuts at
  every length, and accepts only a refusal.
- **Regression tests:** 9 in `snapshot.rs`, run as root and as an ordinary user;
  `screens::a_restore_can_be_undone`; `chroot_safety::a_snapshot_brings_everything_back` on the
  rooted PC; `native_e2e` in the ARM64 emulator with Android 9's C library.
- **Evidence:** `fix/B2.log`, `fix/native_B2.log`.

### B3. Stop killed package operations: fixed

- **Reproduced:** Stop while `gimp` unpacks: dpkg was killed, `poppler-data` was left "in a mess".
- **Cause:** the helper ended every process whose root folder is the Linux system, without looking
  at what it does.
- **Change:** package tools run under a supervisor in the helper that holds a lock. Stop, the death
  of the app and the end of `su` leave it alone. An `apt` that the user started, in the app's
  terminal or in a window of the desktop, is asked to stop and then finishes; only then the rest is
  ended. Setup, restore and exchanging systems refuse to begin while packages change. Ctrl-C in the
  terminal follows the same rule, and now also works for root processes.
- **Regression tests:** 7 in `process/src/gentle.rs`, `a_supervisor_is_asked_instead_of_killed`,
  and on the rooted PC `chroot_safety::stopping_linux_leaves_package_work_alone`.
- **Evidence:** `fix/B3_stoploop.log` (5 of 5 complete), `fix/B3.log` (Stop, terminal window, death
  of the app), `fix/safety.log`.

### B4. Interrupted upgrades stayed broken and were reported as success: fixed

- **Reproduced:** `kill -9` while dpkg replaces an installed package: three of three stayed `iHR`,
  and the app said "All packages updated".
- **Cause:** `dpkg --configure -a` ends with success and leaves such packages as they are; the app
  trusted the exit code. The journal that dpkg leaves behind was not looked at either.
- **Change:** the database decides, not the exit code. Packages marked `reinstreq` are fetched and
  installed again. Every operation begins and ends with this check. If something stays incomplete,
  the result is an error that names it, and the store shows a card with a Repair button until it
  is true no more.
- **Regression tests:** 4 in `package-manager`, `screens::an_interrupted_update_is_shown_until_it_is_repaired`,
  `chroot_safety::an_interrupted_upgrade_is_repaired_or_reported`. The older tests of this part pass
  unchanged.
- **Evidence:** `fix/B4.log`: three of three repaired; without a network an error; repaired once
  online.

### M3. Cancel claimed what it did not do: fixed

- **Reproduced:** "Operation cancelled" while root's dpkg went on, or after a complete installation.
- **Cause:** the app killed its `su` client. It has no power over root's processes.
- **Change:** the supervisor asks apt to stop. A download ends at once. dpkg finishes what it was
  given, because cutting it off is what breaks packages; the button then says "Stopping at the next
  safe point". The message afterwards follows the database: installed, or cancelled.
- **Limit:** an installation that is already unpacking cannot be taken back by Cancel. It can be
  removed afterwards.
- **Regression tests:** `cancelling_leaves_nothing_half_done`, `cancelling_stops_the_sequence`,
  `chroot_safety::cancelling_tells_what_really_happened`.
- **Evidence:** `fix/M3.log`, with a set-uid `su` and a model of Magisk's.

### M6. Time limits of 90 to 120 seconds: fixed with the above

There is no limit on the whole operation any more. A tool counts as stuck only after 5 minutes with
neither output nor processor time. Then the installation script is ended, never dpkg.

### B5. Any app could make DroidDesk start an intent of its choice: fixed

- **Reproduced:** `MainActivity`, which has to be open to the launcher, took any intent with the
  action `INSTALL_STATUS` for an answer of Android's installer and started the intent inside it.
- **Cause:** the answers were sent to the one component that every app can reach, and nothing checked
  who sent them.
- **Change:** answers go to `DroidDeskService`, which is closed to other apps, and count only for the
  installation that runs right now. `MainActivity` does no more than show the app. "Open the desktop"
  needs a random pass that only our own notification carries, or the Home button while DroidDesk is
  the chosen home app. This also fixes m4: an answer is no longer lost when the main screen was
  closed meanwhile.
- **Regression tests:** `trust::strangers_can_only_show_the_app`,
  `trust::answers_belong_to_the_running_installation`,
  `xtask::only_the_main_activity_is_open_to_other_apps` (reads the manifest).
- **Evidence:** `fix/B5.log`: the audit's hostile intents are refused, the genuine way from the
  download to Android's question works. This is a simulation with Java stand-ins; on a phone it is
  **not verified**.

### B8. The first setup with root failed on every phone that never had DroidDesk: found later, fixed

- **This blocker was missed by the audit.** ROOT-01 passed because the test computer had the folder
  of the display before the setup began. On a phone it does not exist then.
- **Reproduced** with the delivered code of 2.1.0: unpacking works, and the first package command
  ends with "bind X11 sockets: No such file or directory".
- **Cause:** the root helper binds `files/tmp/.X11-unix` into the system. Only the X server created
  that folder, and it starts with the first desktop, after the setup.
- **Change:** the app creates the folder, as its own user, before each call of the helper.
- **Regression test:** `first_setup::the_helper_finds_its_folders_before_the_first_desktop`, which
  fails without the change.
- **Evidence:** `fix/B8.log`: the failure of 2.1.0, and a complete setup of Ubuntu with Xfce from an
  empty app folder. On a rooted phone **not verified**.

### M1. The desktop was lost when Android ended the app: fixed for the rooted runtime

- **Reproduced:** the app was killed while the rooted desktop ran. The next start showed "Stopped",
  and starting the desktop killed the session that was still there, with unsaved work.
- **Cause:** the app only knew sessions that it had started in the same process.
- **Change:** the root helper has a command `session-state`. The app asks at its start. A session
  whose processes live and whose display answers is taken over: it shows as running, and Stop ends
  it completely. If the display is gone, the remains are cleaned up.
- **Limit:** without root, the programs belong to the app, and Android ends them with it. There is
  nothing to find again; the app then shows "Stopped", which is true.
- **Found while repeating all tests, and fixed:** a look for sessions in the middle of a start could
  forget the new session and so end it, or show it as stopped. And a desktop of another app counted
  as ours when the start waited for the panels (`fix/M1_race.log`). Now only programs inside our own
  system count. The first part was found by reading; it could not be provoked.
- **Regression test:** `chroot_safety::the_desktop_is_found_again_after_the_app_ended`.
- **Evidence:** `fix/M1.log`. How Android itself ends the app is **not verified** on a phone.

### M2. Updating without a network reported success: fixed

- **Reproduced:** "All packages updated" with no network at all.
- **Cause:** `apt-get update` ends with 0 although it fetched nothing, and the app ignored even a
  real failure.
- **Change:** a list that cannot be fetched is an error that names the address. If other
  repositories answered, their updates are still installed and the error is told afterwards. The
  Updates tab shows the reason and does not claim that everything is up to date. An installation
  that fails only because the lists are missing tells that reason too.
- **Regression tests:** `an_update_without_network_is_an_error`, and the screen test
  `home_store_and_removal`.
- **Evidence:** `fix/M2.log`: Ubuntu in a network namespace without any connection, then with one.

### M4. Installing a package could remove one that the desktop needs: fixed

- **Reproduced:** installing `pipewire-alsa` removed `pulseaudio`, whose removal by hand is refused.
- **Cause:** only removals were simulated beforehand.
- **Change:** installations, updates and repairs first run with removals switched off. If apt needs
  one, the plan is simulated; a protected package in it refuses the action and is named. Other
  packages may still be replaced.
- **Regression test:** `installing_never_takes_the_desktop_along`.
- **Evidence:** `fix/M4.log`: refused by name, `pulseaudio` still installed.

### M5. Full storage: fixed

- **Reproduced:** no check beforehand, and afterwards "dpkg was interrupted".
- **Change:** apt's own estimate (download and installed size) plus 100 MB is compared with the free
  space while apt starts. If it does not fit, apt is stopped before anything is unpacked, and the
  message names both sizes. If the storage fills up all the same, the message says so and leads to
  Repair.
- **Regression tests:** `space::estimates_are_read_from_pieces`, `space::full_storage_is_recognised`,
  `a_full_storage_is_named`.
- **Evidence:** `fix/M5.log`, on a real file system of 2.8 GB: VLC refused with 160 MB free and
  nothing changed; GIMP with the storage filled during unpacking reported the full storage, and
  Repair completed it once there was space.
- **Limit:** the space for the system image itself is still checked at setup as before.

### M7. No way back after an update: a light history, fixed within limits

- **Decision of the owner:** no full copies of 1.6 to 2.3 GB, and no promise of a way back unless
  the original package is really available and verified.
- **Change:** the Updates tab lists recent updates from apt's own log: what was replaced, by what,
  when. "Go back" appears only if a repository still offers the earlier version. The package is then
  downloaded and compared with the repository's signed checksum before anything is changed. Libraries
  and the base system are not listed, because other packages are built on them.
- **Limits, also told in the app:** Ubuntu keeps the version of the release and the newest one, not
  those in between. Termux keeps only the newest one, so without root there is usually no way back.
  A package that shares a version with its library (`curl`) is refused with that reason.
- **Regression tests:** `history::only_updates_in_effect_are_listed`,
  `history::the_way_back_needs_the_real_package`, and the screen test `home_store_and_removal`.
- **Evidence:** `fix/M7.log`: 201 real updates of Ubuntu 24.04; `sudo` back and forward again; `curl`
  refused; `wget` without a network refused with nothing changed.

### M8. `zip` with known weaknesses: fixed

`zip` 9.10.1 replaces 2.6.1. `cargo audit` finds nothing in 269 libraries, and CI runs it.

### m1. One broken package made every action look failed: fixed with B4

The requested package is judged by itself. The other one is named on the card "An installation was
interrupted".

### m2. Storage permission: removed

Neither this version nor 1.3.1 ever asked for it, and no feature uses it. The rooted system never
needed it. **What changes for users:** somebody who runs without root and allowed "Files" by hand in
Android's settings can no longer open `/sdcard` from Linux. The files themselves are not touched.
Regression test: `xtask::only_needed_permissions_are_declared`.

### m3. Refused root led to the other system without a word: fixed

- **Reproduced** with a `su` that refuses: the non-root system was about to be installed.
- **Change:** the setup asks once more and then stops with a clear error. The setup screen says when
  a phone has `su` but did not give root, and can ask again. Before, that needed a restart of the app.
- **Regression test:** `root_refused::a_refusal_is_told_and_can_be_changed`.

### m4. Lost answer of the installer: fixed with B5

### m5. Hanging test: fixed

The notice is read before the comparison, here and in two more places with the same trap.

### m6. `AGENTS.md`, advice to uninstall: fixed

Rules for contributors are written down. `BUILDING.md` now warns against uninstalling.

### m7. Signature of the system image: checked for Ubuntu, open for Kali

- **Change:** the list of checksums must be signed by Ubuntu's image key, which is built into the
  app (fingerprint 8439 38DF 228D 22F7 B374 2BC0 D94A A3F0 EFE2 1092, from the package
  `ubuntu-keyring`). Without a good signature nothing is installed.
- **Regression tests:** six in `signature.rs` and `chroot.rs`, among them every single changed byte
  of a signature, a replaced image, and a signature that is left out.
- **Evidence:** `fix/m7.log`: a genuine signature of Ubuntu's archive is accepted, and refused after
  one changed letter.
- **Not verified:** the signature file of `cdimage.ubuntu.com` itself. That server cannot be reached
  from the test computer. If its format were unexpected, new rooted setups would fail with an error;
  existing systems are not affected. This must be tried before a release.
- **Open:** whether Kali signs its NetHunter list could not be found out. It is protected by HTTPS
  and the checksum as before.

### m8. Wrong owners in systems of 1.3.1: a repair is offered

- **Reproduced** with a system of that shape: 4,933 files belong to the app, `su` and `passwd` have
  no special rights.
- **Change:** Storage shows a card with "Repair", only for such a system, and asks before. The
  distribution's image is downloaded again and serves as the model for owners and rights. No content
  is changed, nothing is reinstalled, and the files in the home folder are left alone.
- **Regression tests:** `rootfs::system_files_get_their_owners_back` and the screen test
  `storage_settings_and_themes`.
- **Evidence:** `fix/m8.log`: 4,930 files corrected, the checksum over all contents is the same before
  and after, `su` works for another user, an unsigned image is refused.
- **Limit:** the system was made in the shape of 1.3.1. A real one from a phone was **not available**.

### Node.js: installation, removal, upgrade, reinstallation

- **x86-64, through the app's store:** installed, a project with 65 packages from the registry ran as
  a server, with a worker thread, crypto and a child process. Removed: `node` is gone, the project
  stays. Installed again: the project runs. Upgraded and put back: the project runs each time.
- **ARM64 under emulation, with apt inside the system:** the same steps with the same results, which
  closes the gaps NODE-04 and NODE-06.
- **Limits:** Ubuntu 24.04 offers one version, so the "newer" one was the genuine package under a
  higher number from a local repository. npm was told to trust the certificate of the test computer's
  proxy. Without root, only a stand-in package was installed (NAT-03).
- **Evidence:** `fix/node_x86.log`, `fix/node_arm64.log`.

### M9. `cargo fmt`: fixed

The whole code was formatted with the default settings in one commit that does nothing else
(`5f68c72`). CI checks it from now on.
