# Upgrade compatibility

What happens to an existing installation. "PC" means the app's engine and root helper on x86-64 with
a real Ubuntu; **no upgrade was tried on a phone.** Evidence names files of the audit's archive.

## From which version

| From | With root | Without root |
|---|---|---|
| 1.3.1 | Linux system, home folder and settings are used as they are. PARTIAL: tested on a PC with data rebuilt in the shape of 1.3.1 | NOT TESTED: no old installation was available |
| 2.0.0 | Same. PASS on a PC with an installation made by 2.0.0 itself | NOT TESTED |
| 2.1.0 | Same. PASS on a PC: this is the system that all later tests used | PASS under emulation, with stand-ins for the desktop programs |

**Signature.** Android accepts an upgrade only with the key of the installed version. Builds with the
development key cannot replace a published version, and nobody should uninstall to get around this:
Android deletes the Linux system then.

## Tests

| ID | Test | Environment | Procedure | Expected | Actual | Evidence | Status |
|---|---|---|---|---|---|---|---|
| COMP-01 | Opening an old system changes nothing | PC, 1.3.1 shape, 179,290 entries | Checksums, modes and owners before and after | Only settings | Only `droiddesk.json` was added | migration.log | PASS |
| COMP-02 | Setup, start and stop in that system | PC | As above | Files stay | Home folder identical, with a name that is not UTF-8, a link and mode 0600. Gone: 366 downloaded installers in apt's cache, which the setup always clears | migration.log | PASS |
| COMP-03 | Settings of 1.3.1 | PC | Old preference file | Taken over once | Theme and skipped update taken over | migration.log | PASS |
| COMP-04 | Files that 1.3.1 unpacked with the wrong owner | PC | Storage, Repair | Offered, not done silently | 4,930 files corrected, all contents identical | m8.log | PASS |
| COMP-05 | A system that the app cannot use | PC | Setup on a damaged or closed root folder | Never replaced | Asks; the old one is set aside and can be put back | B1.log, safety_final.log | PASS |
| COMP-06 | Snapshots of 1.x, 2.0 and 2.1.0 | Unit test | Restore each kind | Restored | Restored. What the old version left out of them cannot come back | `snapshot.rs` | PASS |
| COMP-07 | Installation made by 2.0.0 itself | PC, 148,435 entries | Set up, used and snapshotted with 2.0.0's own code, then opened and used with 2.1.1 | User data unchanged | Opening changed nothing. The first session updated two files with DroidDesk's own rules; own lines in `gtk.css` were kept | upgrade_200.log | PASS |
| COMP-08 | Snapshot made by 2.0.0 | PC | Restore it with 2.1.1 | Restored, nothing lost | Restored. The file with a name that 2.0.0 could not store is missing in the snapshot, but still there in the home folder that was kept | upgrade_200.log | PASS |
| COMP-09 | Upgrade of the APK on a phone | None | See [DEVICE_TEST_RESULTS.md](DEVICE_TEST_RESULTS.md), DEV-50 to DEV-53 | Data stays | | none | BLOCKED |

## What changes for users of 2.1.0

- Snapshots are now `.tar.gz` files. Version 2.1.0 cannot read them. New versions read both kinds.
- Restoring a snapshot keeps the home folder that was there, until the user deletes it. That needs
  space for a second home folder.
- Shared storage: the permission is gone. Without root, `/sdcard` is closed to Linux even if it was
  allowed by hand before. With root nothing changes.
- Files in the app's folder, besides the known ones: `rootfs-previous-DATE` and `usr-previous-DATE`
  (systems set aside), `.droiddesk-home-DATE` beside the home folder (kept homes).

## Going back

Android does not install an older version over a newer one. Within Linux, single packages can go back
if the earlier version can still be had; see M7 in the audit.
