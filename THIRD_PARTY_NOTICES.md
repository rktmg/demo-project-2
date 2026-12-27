# Third-party software notices

Update this file whenever a bundled component changes.

## Bundled

**Termux:X11 server, `libXlorie.so`**
GPL-3.0, Copyright the Termux:X11 contributors.
<https://github.com/termux/termux-x11/tree/455aeee72caa1f81aef74dffe158b0b68179ae6e>, with one local
change. `vendor/libXlorie/README.md` lists the source of every part. It includes the X.Org server,
its libraries, pixman, libepoxy, libtirpc, bzip2 and libandroid-shmem under MIT and BSD-style
licenses, whose notices are in `LICENSES/XLORIE.txt`.

**Termux:X11 input handling, restated in Rust**
GPL-3.0. Derived in part from Chromium: Copyright 2013 The Chromium Authors. All rights reserved.
Redistribution and use in source and binary forms, with or without modification, are permitted
provided that the following conditions are met: (1) Redistributions of source code must retain
the above copyright notice, this list of conditions and the following disclaimer. (2)
Redistributions in binary form must reproduce the above copyright notice, this list of conditions
and the following disclaimer in the documentation and/or other materials provided with the
distribution. (3) Neither the name of Google Inc. nor the names of its contributors may be used to
endorse or promote products derived from this software without specific prior written permission.
THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR
IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER
IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT
OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

**PRoot, `libproot.so` and `libproot-loader.so`**
GPL-2.0-or-later, Copyright 2015 STMicroelectronics, the PRoot and Termux developers. Version 5.1.107 of
<https://github.com/termux/proot>, compiled from the source in `vendor/proot`, with the change
in `vendor/proot/droiddesk.patch`. License text:
`LICENSES/GPL-2.0.txt`. Used here under version 3 together with the rest. One header of it has
definitions from the GNU C Library, Copyright 1995-2020 Free Software Foundation, LGPL-2.1-or-later.

**talloc 2.4.2, inside `libproot.so`**
LGPL-3.0-or-later, Copyright 2004-2023 Andrew Tridgell, Stefan Metzmacher and the Samba team.
<https://talloc.samba.org>. Source in `vendor/talloc`, license text in `LICENSES/LGPL-3.0.txt`. Whoever
changes it can build the app again with `cargo xtask apk`.

**Mesa 25.2.8, Turnip driver, `libdroiddesk_turnip.so`**
MIT. Copyright the Mesa contributors, among them Google, Intel, Red Hat and Valve. It includes Berkeley
SoftFloat, xxHash and a sorting library of the Fuchsia project under BSD licenses, and headers of the
Khronos Group under Apache-2.0. All notices and texts: `LICENSES/MESA.txt`. `vendor/turnip/README.md` names the source and the commands. It includes the
kernel's interface description `msm_kgsl.h` (GPL-2.0 with the exception for system calls).

**Wallpaper "sunset wave"**
Pexels photo 29612109, "Vibrant Abstract 3D Render of Ribbon-Like Structure" by Steve A Johnson,
resized. Pexels License: free to use and modify; unaltered copies may not be
sold or offered on other photo or wallpaper platforms.
<https://www.pexels.com/photo/29612109/>

**Rust libraries, fonts and icons**
Listed with their license texts in `LICENSES/RUST-CRATES.txt` and in the app under "Rust
libraries". The interface uses Ubuntu Light (Ubuntu Font Licence), Hack (MIT and Bitstream Vera),
Noto Emoji (OFL), emoji-icon-font (MIT) and Phosphor icons (MIT). TLS certificates come from Mozilla's list
(CDLA-Permissive-2.0).

**Rust's standard library and compiler runtimes**
The standard library is MIT OR Apache-2.0, Copyright the Rust project contributors,
<https://github.com/rust-lang/rust>. The crates inside it are listed in `LICENSES/RUST-CRATES.txt`. The native
files contain small parts of the compilers' own runtimes: LLVM's under Apache-2.0 with the LLVM exception, and,
in the Turnip driver, GCC's under GPL-3.0 with the GCC Runtime Library Exception.

## Installed at run time

DroidDesk lets the owner of the phone download packages directly from Ubuntu, Mozilla and Microsoft.
Each package keeps its own license. Microsoft's build of VS Code is not free software; its terms apply.

## No longer bundled

The Termux bootstrap was part of the APK up to version 2.1.1. Flutter, Dart, AndroidX and Kotlin
libraries were part of 1.3.1.

## No endorsement

Names of projects and products only identify them. DroidDesk is not an official product of any
of them.
