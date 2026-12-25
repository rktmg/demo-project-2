# DroidDesk notices

Copyright (C) 2026 orailnoor and DroidDesk contributors.

DroidDesk is free software licensed under the GNU General Public License, version 3 only. See
[LICENSE](LICENSE).

Since version 2 it is a rewrite in Rust of DroidDesk 1.3.1. It keeps that version's configuration
files, artwork and behaviour. Version 3 runs Ubuntu without root.

DroidDesk incorporates and builds on Termux:X11, which is licensed under GPL-3.0:

- `vendor/arm64-v8a/libXlorie.so` is its X server and renderer, in binary form and unmodified by
  the rewrite. `vendor/libXlorie/README.md` tells its exact source.
- The finger gestures in `crates/display` and the on-screen keyboard logic in `crates/android`
  restate its input classes in Rust. Parts of those classes came from Chromium, Copyright The
  Chromium Authors, under a BSD-style license; see THIRD_PARTY_NOTICES.md.

Copyright remains with the Termux:X11 contributors.

DroidDesk starts Ubuntu with PRoot (GPL-2.0-or-later, Copyright STMicroelectronics and others), which
uses talloc (LGPL-3.0-or-later, Copyright Andrew Tridgell and others). Both are compiled from the
sources in `vendor/proot` and `vendor/talloc`; `vendor/proot/droiddesk.patch` is a change to PRoot. `vendor/turnip` holds a graphics driver of the
Mesa project (MIT), compiled from unchanged source.

DroidDesk also installs software from Ubuntu and, if the user chooses it, from Mozilla and Microsoft.
It remains under its own licenses. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and the license
files of each package.

DroidDesk is an independent project. It is not affiliated with, sponsored by, or endorsed by
Canonical, Ubuntu, Termux, the Termux:X11 project, the PRoot developers, Mesa, or any other project
whose software it contains or can install. Names and marks belong to their owners and only identify
compatible software.

This software is provided without warranty; see the GPL for details.
