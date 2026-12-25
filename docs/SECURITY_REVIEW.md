# Security review

25 December 2026, version 3.0.0. The review was made by the author of the changes, by reading, by tests
and by simulations on a PC. **It is not an independent audit, and nothing was tried on a phone.** The
review of 2.1.1 is in the history of this file.

## Who is trusted

| Party | Trust |
|---|---|
| The user, in the app's own screens | Full, within what Android allows the app |
| Programs inside Ubuntu | **The same rights as the app.** They can read and change everything in its private storage, also snapshots and settings, and use the network and, if it was allowed, the microphone. PRoot is no wall against a hostile program. They cannot reach other apps, the phone's files or its system: this is Android's wall around every app |
| Other Android apps | None |
| Servers of Ubuntu, GitHub, Mozilla, Microsoft | Only through signatures or checksums over HTTPS |

With root gone, a hostile program in Ubuntu can no longer take over the phone. That was the largest
risk of versions 1 and 2.

## Tests

| ID | Subject | How it was checked | Result | Status |
|---|---|---|---|---|
| SECR-01 | No root | Search of the whole source for `su`, `chroot`, `mount`, `setns`, set-uid; the APK's programs listed | None. "chroot" and "rootfs" remain as names in old snapshots and folders | PASS |
| SECR-02 | Runs without privilege | All tests with Ubuntu: user 10123, no capability, `NoNewPrivs`, no `su` on the machine | Works | PASS on PC and in the ARM64 machine |
| SECR-03 | Entry points for other apps | Unit test on the manifest | Only `MainActivity` | PASS |
| SECR-04 | Permissions | Unit test on the manifest | 8, each with a use. New: `RECORD_AUDIO`, asked for only when the user turns the microphone on. No access to the phone's files | PASS |
| SECR-05 | Archives that try to leave their folder | Unit tests: `../`, absolute names, links, hard links, in images and snapshots | Refused | PASS |
| SECR-06 | Image of the system | Unit tests and a local server: other image, damaged image, old or missing signature | Refused, nothing installed | PASS. Ubuntu's own server was not reachable |
| SECR-07 | Launcher socket, X server hand-over | Unit tests; peers with another user id | Refused | PASS |
| SECR-08 | Text of the user in commands | Reading: names of packages, versions, snapshots and apps are checked; programs get lists of arguments, never a shell line, except in the terminal | As expected | PASS |
| SECR-09 | Files written into Ubuntu by the app | Unit test: a link in the place of a file | Replaced, not followed | PASS |
| SECR-10 | Update of the app | Unit tests: size, hash, package, certificate | Refused if wrong. Never run on Android | PARTIAL |
| SECR-11 | Known weaknesses in libraries | `cargo audit`, database of 24 December 2026 | None in 265 | PASS |
| SECR-12 | Unsafe Rust | Clippy: every block explains itself. Only `android`, `ui`, `shim-launch` have any | | PASS |
| SECR-13 | Network | No open port. PulseAudio, D-Bus and X listen on sockets in the private folder only | | PASS |

## Remaining risks

- **C code**: PRoot with talloc, the X server and, if turned on, the graphics driver. PRoot has a change
  of our own, see `vendor/proot/droiddesk.patch`. The X server is a binary whose origin was compared, not
  built again.
- A program in Ubuntu can go past PRoot's translation. It gains nothing by it, since it has the app's
  rights anyway.
- The checksum at the end of a snapshot finds damage, not forgery.
- An old image with a valid old signature would be accepted. The first update closes what it lacks.
- targetSdk 28 is needed to start programs from the app's storage on Android 10 and later. It also means
  that Android applies older rules to the app, and that Google Play does not accept it.
- Names are looked up at the phone's own name server, then at Google and Cloudflare if it does not answer.
- `apt` and `npm` run what their packages contain. The app adds no check of its own.
