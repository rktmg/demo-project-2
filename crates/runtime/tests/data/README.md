Test data for `src/signature.rs`: a checksum list, the public part of a key that was made for this
purpose and thrown away, and two detached signatures (SHA-512 as text, SHA-256 as bytes). Made with:

```sh
gpg --batch --passphrase '' --quick-gen-key "DroidDesk test, not a real key" rsa2048 sign never
gpg --export --export-options export-minimal > test-key.gpg
gpg --digest-algo SHA512 -a -b -o SHA256SUMS.gpg SHA256SUMS
gpg --digest-algo SHA256 -b -o SHA256SUMS.sha256.sig SHA256SUMS
```
