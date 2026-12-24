# DroidDesk notices

Copyright (C) 2026 orailnoor and DroidDesk contributors.

DroidDesk is free software licensed under the GNU General Public License, version 3 only. See
[LICENSE](LICENSE).

Version 2 is a rewrite in Rust of DroidDesk 1.3.1. It keeps that version's configuration files,
artwork and behaviour.

DroidDesk incorporates and builds on Termux:X11, which is licensed under GPL-3.0:

- `vendor/arm64-v8a/libXlorie.so` is its X server and renderer, in binary form and unmodified by
  the rewrite. `vendor/libXlorie/README.md` tells its exact source.
- The finger gestures in `crates/display` and the on-screen keyboard logic in `crates/android`
  restate its input classes in Rust. Parts of those classes came from Chromium, Copyright The
  Chromium Authors, under a BSD-style license; see THIRD_PARTY_NOTICES.md.

Copyright remains with the Termux:X11 contributors.

DroidDesk also distributes or installs software from Termux, Termux:X11, the Termux User
Repository, PRoot-Distro, Ubuntu, Kali and others. It remains under its own licenses. See
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and the license files of each package.

DroidDesk is an independent project. It is not affiliated with, sponsored by, or endorsed by
Termux, the Termux:X11 project, TUR, Canonical, Ubuntu, Debian, Kali, or any other project whose
software it can install. Names and marks belong to their owners and only identify compatible
software.

This software is provided without warranty; see the GPL for details.
