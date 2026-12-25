# Security review

25 December 2026, version 2.1.1. The review was made by the author of the changes, by reading, by tests
and by simulations on a PC. **It is not an independent audit, and nothing was tried on a phone.**

## Who is trusted

| Party | Trust |
|---|---|
| The user, in the app's own screens | Full, also as root inside Linux |
| Programs inside the Linux system | With root they run as root in a chroot. **A chroot is no wall against root**: a hostile program there can take over the phone. This is the design of the rooted mode since 1.x |
| Other Android apps | None |
| Servers of Ubuntu, Kali, Termux, GitHub | Only through signatures or checksums over HTTPS, see below |

## Findings and their state

| ID | Subject | State | Evidence |
|---|---|---|---|
| B5 | Any app could make DroidDesk start an intent of its choice | Fixed. Simulation only | `trust.rs`, B5.log |
| m2 | Storage permission without a use | Removed | xtask test |
| m7 | Signature of the Ubuntu image | Checked against a built-in key. The real signature file could not be fetched here | `signature.rs`, m7.log |
| m7 | Signature of the Kali list | **Open** | HTTPS and SHA-256 only |
| M8 | Six advisories in `zip` 2.6.1 | Fixed with 9.10.1; no advisory in any library | cargo-audit.log |
| M4 | An installation could remove packages that the desktop needs | Fixed | M4.log |

## Tests

| ID | Test | Environment | Procedure | Expected | Actual | Evidence | Status |
|---|---|---|---|---|---|---|---|
| SECR-01 | Entry points for other apps | Unit test on the manifest | List exported components | Only the main screen | Only `MainActivity`, with the launcher's filter | `only_the_main_activity_is_open_to_other_apps` | PASS |
| SECR-02 | Hostile intents to it | Simulation, Java stand-ins | Foreign `INSTALL_STATUS`, forged "open desktop" | Ignored | Ignored; the genuine way works | B5.log | PASS |
| SECR-03 | The same on a phone | None | DEV-12 | Ignored | | none | BLOCKED |
| SECR-04 | Permissions | Unit test on the manifest | Compare with the features | Only used ones | 7, all used | `only_needed_permissions_are_declared` | PASS |
| SECR-05 | Archives that try to leave their folder | Unit tests | `../`, absolute names, links, hard links, in images and snapshots | Refused | Refused | `rootfs`, `bootstrap`, `snapshot` | PASS |
| SECR-06 | Replaced system image | Unit test with a local server | Other image and checksum, old signature, no signature | Refused, nothing installed | Refused | `an_image_needs_the_publishers_signature` | PASS |
| SECR-07 | Forged signature | Unit test | Change each byte | Refused | Refused | `everything_else_is_refused` | PASS |
| SECR-08 | Genuine signature of Ubuntu's archive | Real file, PC | Check with the key of 2018; change one letter | Accepted; refused | As expected | m7.log | PASS |
| SECR-09 | Commands to root | Reading | Follow every call of `su` | Only the helper, arguments quoted, fixed commands | So. Names of packages, versions, snapshots and folders are checked before use | `su.rs`, `root.rs` | PASS |
| SECR-10 | Repair of owners gives special rights back | Unit test and PC | Links to files outside, contents | Links not followed, no content changed | As expected | m8.log | PASS |
| SECR-11 | Damaged or changed snapshot | Unit test | Change, cut, append | Refused before anything changes | Refused | `any_damage_is_noticed_before_anything_changes` | PASS |
| SECR-12 | Update of the app | Unit tests | Wrong size, hash, package, certificate | Refused | Refused; never run on Android | `update.rs`, `installer.rs` | PARTIAL |
| SECR-13 | Known weaknesses in libraries | `cargo audit`, database of 24 December 2026 | Scan `Cargo.lock` | None | None in 269 | cargo-audit.log | PASS |
| SECR-14 | Unsafe Rust | Clippy | `undocumented_unsafe_blocks` | Each block explained | Each explained | clippy | PASS |

## Remaining risks

- The checksum at the end of a snapshot finds damage, not forgery. Snapshots lie in the app's private
  folder; whoever can write there can do more already.
- An old image with a valid old signature would be accepted. The first update inside Linux closes
  what it lacks.
- The bundled `libXlorie.so` is a binary of a third party. Its origin was compared, not built again.
- targetSdk 28 is needed to start programs without root on Android 10 and later. It also means that
  Android applies older, weaker rules to the app, and that Google Play does not accept it.
- `apt` and `npm` run what their packages contain. The app adds no check of its own.
