# Release checklist for 3.0.0

A release needs every box. The signed APK is made last. How to sign is in
[RELEASING.md](../RELEASING.md).

## Done here

- [x] Root, chroot and Termux removed; Ubuntu in PRoot is the only runtime
- [x] `cargo fmt --check`, Clippy for PC and Android, `cargo test`, `cargo audit`
- [x] Complete life cycle with a real Ubuntu as an ordinary user, all four desktops, on a PC
- [x] Interrupted, damaged and impossible installations; interrupted updates
- [x] Data in the shape of 1.3.1, snapshots made by 2.1.1: opened without a change, brought over
- [x] The real `libXlorie.so` outside Android: XFCE, input, clipboard, turning, coming back
- [x] All third-party sources collected and checked; notices compared with them
- [x] Everything but `libXlorie.so` rebuilt byte for byte from the published source
- [x] Test build: package, version, architecture, structure and signature checked. **It carries the
      development key and is not a release**

## Needs the owner

- [ ] **Tests on phones**: DEV-01 to DEV-31 and DEV-50 to DEV-52 in
      [DEVICE_TEST_RESULTS.md](DEVICE_TEST_RESULTS.md) must pass
- [ ] **DEV-02 first of all.** It is the only proof that the check of the signature fits Ubuntu's real
      file, and that Android starts PRoot
- [ ] **Signature with the key of 1.3.1.** No key was created, replaced or asked for
- [ ] The CI workflow runs once on GitHub, with the NDK
- [ ] Decide whether `libXlorie.so` is shipped as it is or rebuilt with NDK r28c, see
      [COMPLIANCE.md](../COMPLIANCE.md)
- [ ] A word to users with root before the update: make a snapshot first

## At the release

- [ ] `cargo xtask apk --key … --cert … --out droiddesk-3.0.0.apk`
- [ ] `apksigner verify --print-certs`: same certificate as 1.3.1
- [ ] Upgrade over the published 1.3.1 on a phone, once more with this very file
- [ ] Tag, release notes, source archive and the archive of `DROIDDESK_BUILD_STD=1 cargo xtask sources`
