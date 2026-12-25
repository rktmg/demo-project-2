# Releasing

The app asks `https://api.github.com/repos/orailnoor/DroidDesk/releases/latest` for updates, at
most every six hours.

## The key

Android and the app itself accept an update only if it has the same key as the installed
version. **Use the existing release key**; a new one would force every user to uninstall and lose
their Linux files. Never commit it.

`xtask` reads an unencrypted PKCS#8 key and a certificate. To convert the Java keystore of the
earlier releases, on an encrypted disk:

```sh
keytool -importkeystore -srckeystore droiddesk-release.jks -srcalias droiddesk \
  -destkeystore release.p12 -deststoretype PKCS12
openssl pkcs12 -in release.p12 -nodes -nocerts | openssl pkcs8 -topk8 -nocrypt -out key.pem
openssl pkcs12 -in release.p12 -nokeys -clcerts | openssl x509 -out cert.pem
```

## Each release

1. Work through [docs/RELEASE_CHECKLIST.md](docs/RELEASE_CHECKLIST.md) and the open points in
   [COMPLIANCE.md](COMPLIANCE.md).
2. Run `cargo xtask api` with the `android.jar` of API 28 and of the newest Android.
3. Set `version` under `[workspace.package]` in `Cargo.toml` and in `crates/shim-launch`. The
   version code follows from it: 3.0.1 becomes 30001.
4. `cargo xtask licenses` and `cargo test --workspace`
5. `cargo xtask apk --key key.pem --cert cert.pem --out droiddesk-3.0.1.apk`
6. `apksigner verify --print-certs droiddesk-3.0.1.apk`: compare the certificate with the
   previous release.
7. `cargo xtask sources droiddesk-3.0.1-third-party-source.tar.xz`
8. Create the GitHub release `v3.0.1` with the APK as its first `.apk` file and both source
   archives. The licenses do not allow the APK without them. The release notes appear in the app; keep them short.

Drafts and pre-releases are not offered to users.
