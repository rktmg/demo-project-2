# Source of libXlorie.so

`vendor/arm64-v8a/libXlorie.so`, SHA-256
`36dad3cb3637e8d33d5deb26c4d8805582884b45cc1db3aff2cbc5f9fd2651a6`, GNU build ID
`ec7da302025caa43e288f683b6dff7f1d881d814`, is the X server of
[Termux:X11](https://github.com/termux/termux-x11), licensed under **GPL-3.0**.

## Corresponding source

| | |
|---|---|
| Repository | <https://github.com/termux/termux-x11> |
| Commit | [`455aeee72caa1f81aef74dffe158b0b68179ae6e`](https://github.com/termux/termux-x11/tree/455aeee72caa1f81aef74dffe158b0b68179ae6e), 7 July 2026 |
| Local change | [`droiddesk.patch`](droiddesk.patch) |
| Compiler named in the file | Android NDK r28c, clang 19.0.1 |
| Version of Termux:X11 | Has no release numbers for this part. X.Org server 21.1, the state of April 2026 |

```sh
git clone https://github.com/termux/termux-x11 && cd termux-x11
git checkout 455aeee72caa1f81aef74dffe158b0b68179ae6e
git submodule update --init --recursive    # or: the folder termux-x11 of the source archive
git apply /path/to/DroidDesk/vendor/libXlorie/droiddesk.patch
./gradlew assembleDebug    # needs the Android SDK, NDK 28.2 and CMake
```

The library is then inside the APK at `lib/arm64-v8a/libXlorie.so`.

Submodules in `app/src/main/cpp` at that commit:

| Part | Commit | Source | License |
|---|---|---|---|
| xserver | `38efdcada1609139cb6673e1a4d0ebc8a96306f0` | gitlab.freedesktop.org/xorg/xserver | MIT and similar |
| libx11 | `6c75545a1deb51f5903992c52af6bc35cc9bc103` | gitlab.freedesktop.org/xorg/lib/libx11 | MIT and similar |
| libxau | `a9c65683e68b3a4349afee5d7673b393fb924d2e` | gitlab.freedesktop.org/xorg/lib/libxau | MIT |
| libxcvt | `dd8631c61465cc0de5e476c7a98e56528d62b163` | gitlab.freedesktop.org/xorg/lib/libxcvt | MIT |
| libxdmcp | `1192d3bc407348ff316bd3bffc791b3ac73f591b` | gitlab.freedesktop.org/xorg/lib/libxdmcp | MIT |
| libxfont | `2c2e44c94ef17ecd5003a173237b57b315e28d93` | gitlab.freedesktop.org/xorg/lib/libxfont | MIT, BSD |
| libfontenc | `780d1f6f192a331de7b298a96e23ebc44d2a884b` | gitlab.freedesktop.org/xorg/lib/libfontenc | MIT |
| libxkbfile | `42e5dedd7fd3c7c73f3870a8751893c03c1afc69` | gitlab.freedesktop.org/xorg/lib/libxkbfile | MIT and similar |
| libxshmfence | `89f064748554e11832a3ec783945e1f4c7fe846e` | gitlab.freedesktop.org/xorg/lib/libxshmfence | MIT |
| libxtrans | `cf05ba4a10c90da2c63805a5375e983b174e28b0` | gitlab.freedesktop.org/xorg/lib/libxtrans | MIT and similar |
| xkbcomp | `2c7789785981ad1fce3858c726615b49293f7de0` | gitlab.freedesktop.org/xorg/app/xkbcomp | MIT and similar |
| xorgproto | `c18d2bc22813793bba7f0e4e603c0104d7724802` | gitlab.freedesktop.org/xorg/proto/xorgproto | MIT and similar |
| pixman | `9cc163c9da0fb4da430641715313d95a6ec466d9` | gitlab.freedesktop.org/pixman/pixman | MIT |
| libepoxy | `c84bc9459357a40e46e2fec0408d04fbdde2c973` | github.com/anholt/libepoxy | MIT |
| libtirpc | `5ca4ca92f629d9d83e83544b9239abaaacf0a527` | github.com/alisw/libtirpc | BSD-3-Clause |
| bzip2 | `6a8690fc8d26c815e798c588f796eabe9d684cf0` | gitlab.com/bzip2/bzip2 | bzip2 license |

`lorie/shm` contains libandroid-shmem (BSD-3-Clause). The texts are in `LICENSES/XLORIE.txt`.

## How this was found

Nobody recorded the build. On 25 and 26 December 2026 the file was compared with the project's history.
It entered DroidDesk's repository on 9 July 2026 and got its present form on 16 July.

1. All texts that commit `455aeee7` added are in the file, and the ones it removed are not.
2. Of the 14 texts that commit `1b86096d` (12 July) added, only one common word is there. The file is
   older than that.
3. Between the two, only `c886dca4` (8 July) changed native code: it moved to X.Org server 21.1.24.
   That version tests `gWidth > 0` in `miPolyGlyphBlt`; the version before tests `gWidth != 0`.
   The machine code at `0x20160c` does the latter.
4. `aa74aac3`, the one other commit in this range, changes a settings page of the Android app.
5. All 335 longer texts in `lorie/*.c` were looked up. 30 belong to debug output of `shmem.c` that
   is compiled out. The other two are the path in `droiddesk.patch`; the machine code of
   `Java_com_termux_x11_CmdEntryPoint_start` shows the replacement in the same place.
6. On 26 December 2026 the library was built from this source and the change, with Clang 18 and the
   public headers of Android 9 and 14 instead of the NDK. All readable texts of the two files are the
   same, except for the compiler's. Both ask Android for the same functions, but for two that belong to
   the compiler, and export the same functions, but for one of pixman's for the processor's vector unit,
   which that build left out. It ran an XFCE desktop like the shipped file.

## Who built it

Everything found points to Termux:X11's own GitHub Actions, <https://github.com/termux/termux-x11>, for both the
source and the build. One text in the finished file was changed afterwards for DroidDesk. An earlier version
of this page assumed a separate, unpublished copy of the repository; nothing supports that.

The history of <https://github.com/orailnoor/DroidDesk> holds two versions of the file,
`app/android/app/src/main/jniLibs/arm64-v8a/libXlorie.so`:

| Commit of DroidDesk | Date | SHA-256 |
|---|---|---|
| `85758ac` | 9 July 2026 | `568a4ab5337ebfb8281e71b3eb32f8a5c682db139a758068519ce5f8d37c75f7` |
| `bf131a8` | 16 July 2026 | `36dad3cb3637e8d33d5deb26c4d8805582884b45cc1db3aff2cbc5f9fd2651a6`, the file in use |

1. Both have the same size, 3,511,584 bytes, and the same build ID. A linker computes the build ID from
   the content, so two builds with different content cannot share it.
2. They differ in one text at `0x51a5a`: `/data/data/com.termux/files/usr/tmp` in the first,
   `/data/data/com.orailnoor.droiddesk` and a zero byte in the second. Exchanging that text in either
   file gives the checksum of the other:

   ```sh
   git show 85758ac:app/android/app/src/main/jniLibs/arm64-v8a/libXlorie.so |
     perl -pe 's#/data/data/com\.termux/files/usr/tmp#/data/data/com.orailnoor.droiddesk\0#' | sha256sum
   ```
3. So the first file has no change of DroidDesk's at all. `droiddesk.patch` is the same change as source.
4. The paths in it begin with `/home/runner/work/termux-x11/termux-x11`. That is where GitHub Actions puts a
   repository named `termux-x11`. The workflow there is `.github/workflows/debug_build.yml`, which runs
   `./gradlew assembleDebug` for each commit and offers the result as "nightly".
5. The Java files that came with the first version are Termux:X11's of that week.

DroidDesk sets `TMPDIR` before it starts the server, so the changed text is never used, and an unmodified
build of the commit can take the file's place.

## What is not proven

- **The original download was not compared.** "Nightly" only keeps the newest build, and the list of past
  runs could not be read. A fork that is also named `termux-x11` and has the same content would leave the same
  traces.
- The commit after it, `aa74aac3`, gives the same native code. The run may have been for that one.
- **The file was not rebuilt byte for byte**, because NDK r28c was not available. See point 6 above.
