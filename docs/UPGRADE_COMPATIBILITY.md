# Upgrade compatibility

What happens to an existing installation when version 3 replaces it. "PC" means the app's engine on
x86-64; **no upgrade was tried on a phone.**

**Signature.** Android accepts an upgrade only with the key of the installed version. Builds with the
development key cannot replace a published version, and nobody should uninstall to get around this:
Android deletes the Linux system then.

## What version 3 does with older systems

It never starts, changes or deletes them by itself. Ubuntu goes into a folder of its own.

| Found on the phone | Offered |
|---|---|
| System installed by 1.3.1 with root. Its files belong to the app | Copy the home folder into Ubuntu |
| System installed by 2.x with root. Its files belong to root | Nothing: an app without root can neither read nor delete them. **Make a snapshot before the update**, or copy the files with a file manager that has root access. The space becomes free only with "Clear storage" in Android's settings, which also deletes Ubuntu |
| Termux system of 1.x or 2.x without root | Copy the home folder; delete the system, after a question |
| Snapshots | Restore. From a system with root into the home folder, with the packages; from Termux into the folder `DroidDesk-2` |
| Settings | Kept. Those about root and Kali are ignored |

## Tests

| ID | Test | Environment | Result | Status |
|---|---|---|---|---|
| COMP-01 | Opening, installing Ubuntu beside it, starting and stopping: checksums, modes and links of 179,000 old files before and after | PC, data rebuilt in the shape of 1.3.1 | Identical | PASS |
| COMP-02 | Copy of a home folder with a name that is not UTF-8 | PC | 58 files, identical | PASS |
| COMP-03 | Snapshot made by the code of 2.1.1 of a system with root | PC | Home folder and packages restored; the present home was kept and could be put back | PASS |
| COMP-04 | Snapshot made by the code of 2.1.1 of a Termux system | PC | In a folder of its own, modes kept | PASS |
| COMP-05 | A system that really belongs to root | PC | Named as such; copying and deleting refused with a reason; nothing changed | PASS |
| COMP-06 | Snapshots of 1.3.1 and 2.0 (`.zip`) | Unit test | Restored | PASS |
| COMP-07 | Old Termux system deleted on request | PC | Gone; nothing else changed | PASS |
| COMP-08 | Upgrade of the APK on a phone | None | | BLOCKED, DEV-50 to DEV-52 |

## Going back

Android does not install an older version over a newer one. The old systems stay complete, so an older
version could use them again; but that needs an uninstallation, which deletes them. So there is no way
back in practice. Within Ubuntu, single packages can go back if the earlier version can still be had.
