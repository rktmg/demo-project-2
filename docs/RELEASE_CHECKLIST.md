# Release checklist for 2.1.1

A release needs every box. The signed APK is made last. How to sign is in
[RELEASING.md](../RELEASING.md).

## Done here

- [x] Blockers B1 to B5 and B8 fixed, each with a regression test
- [x] All other findings of the audit fixed, or limited as described there
- [x] `cargo fmt --check`, Clippy for PC, Android and both shims, `cargo test`
- [x] Known weaknesses in libraries: none
- [x] Life cycles with and without root, on a PC and under ARM64 emulation
- [x] Data of 1.3.1 (shape) and 2.0.0 (genuine) opened without loss, on a PC
- [x] Test build: package, version, architecture, structure and signature checked. **It carries the
      development key and is not a release**

## Needs the owner

- [ ] **B6: tests on phones.** At least DEV-01 to DEV-12, DEV-20 to DEV-28, DEV-40, DEV-41 and
      DEV-50 to DEV-52 in [DEVICE_TEST_RESULTS.md](DEVICE_TEST_RESULTS.md) must pass
- [ ] **DEV-20 first of all**: a new setup from Ubuntu's real server. It is the only proof that the
      check of the signature fits Ubuntu's real file
- [ ] **B7: signature with the key of 1.3.1.** No key was created, replaced or asked for
- [ ] The CI workflow runs once on GitHub

## Needs somebody with network access to the sources

- [ ] Copies of the sources of `libXlorie.so` and the bootstrap beside the APK, see
      [COMPLIANCE.md](../COMPLIANCE.md)
- [ ] The links in `vendor/libXlorie/README.md` and `LICENSES/BOOTSTRAP.txt` work
- [ ] Kali: a setup, and whether its list is signed

## At the release

- [ ] `cargo xtask apk --key … --cert … --out droiddesk-2.1.1.apk`
- [ ] `apksigner verify --print-certs`: same certificate as 1.3.1
- [ ] Upgrade over the published 1.3.1 on a phone, once more with this very file
- [ ] Tag, source archive and release notes. Notes should mention: new snapshot format, storage
      permission removed, Repair for systems of 1.3.1
