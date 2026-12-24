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

1. Work through the device checklist in [docs/TESTING.md](docs/TESTING.md) and the open points in
   [COMPLIANCE.md](COMPLIANCE.md).
2. Run `cargo xtask api` with the `android.jar` of API 28 and of the newest Android.
3. Set `version` under `[workspace.package]` in `Cargo.toml` and in both `shim` crates. The
   version code follows from it: 2.1.3 becomes 20103.
4. `cargo xtask licenses` and `cargo test --workspace`
5. `cargo xtask apk --key key.pem --cert cert.pem --out droiddesk-2.1.3.apk`
6. `apksigner verify --print-certs droiddesk-2.1.3.apk`: compare the certificate with the
   previous release.
7. Create the GitHub release `v2.1.3` with the APK as its first `.apk` file, `droiddesk-termux`,
   and the source archive. The release notes appear in the app; keep them short.

Drafts and pre-releases are not offered to users.
