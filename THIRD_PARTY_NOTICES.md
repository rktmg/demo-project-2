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

**Termux bootstrap, `bootstrap-aarch64.zip`**
Release `bootstrap-2026.07.12-r1+apt.android-7`, unmodified. 79 packages under their own licenses,
whose texts are inside at `share/doc/` and `share/LICENSES/`. `LICENSES/BOOTSTRAP.txt` lists version,
license and source of each one.
<https://github.com/termux/termux-packages/tree/ac0c611f678d1e9555e3d394616c3fca9995770d>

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

## Installed at run time

DroidDesk lets the owner of the phone download packages directly from Termux, Termux:X11, TUR,
Ubuntu, Kali, Debian, Mozilla and Microsoft. Each package keeps its own license. Microsoft's
build of VS Code is not free software; its terms apply.

## No longer bundled

PRoot, talloc and libandroid-shmem were in the APK of version 1.3.1 but unused. Flutter, Dart,
AndroidX and Kotlin libraries are no longer used either.

## No endorsement

Names of projects and products only identify them. DroidDesk is not an official product of any
of them.
