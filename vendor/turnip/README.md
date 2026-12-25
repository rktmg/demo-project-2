# Turnip, Mesa's driver for Adreno

`libvulkan_freedreno.so` is a Vulkan driver for Ubuntu programs on ARM64. It talks to the graphics
chip through KGSL, the kernel interface of Android phones with a Snapdragon processor. Ubuntu's own
build of this driver lacks that part. It is C, C++ and generated code of the Mesa project, without
changes, and not part of DroidDesk's Rust code.

| | |
|---|---|
| Version | Mesa 25.2.8 |
| Source | `mesa_25.2.8.orig.tar.xz` of the Ubuntu archive, <http://archive.ubuntu.com/ubuntu/pool/main/m/mesa/> |
| SHA-256 of the source | `097842f3e49d996868b38688db87b006f7d4541e93ce86d2f341d8b3e7be7c93` |
| SHA-256 of the driver | `4f921fe517e4026162ed9d4c3014debfecf5c96eff2e94cdf051ec9b223163c0` |
| License | MIT, see `LICENSES/MESA.txt` |

**It has never run on a graphics chip.** What was tried is in `docs/TESTING.md`. The app offers it as
experimental on phones with `/dev/kgsl-3d0`, and keeps it only if `vulkaninfo` finds the chip.

## Building it

On Ubuntu 24.04 with GCC 13.3.0 for ARM64 and Meson 1.8.5:

1. `debootstrap --download-only --arch=arm64 --variant=minbase --components=main,universe --include=libc6-dev,libstdc++-13-dev,libx11-dev,libx11-xcb-dev,libxcb1-dev,libxcb-dri3-dev,libxcb-present-dev,libxcb-sync-dev,libxcb-xfixes0-dev,libxcb-randr0-dev,libxcb-shm0-dev,libxshmfence-dev,libxrandr-dev,libdrm-dev,libexpat1-dev,zlib1g-dev,libzstd-dev noble DL http://ports.ubuntu.com/ubuntu-ports`,
   and unpack each package with `dpkg-deb -x` into a folder SYSROOT. `noble` itself does not change any more,
   so these are always the same 163 packages.
2. Write the path of that folder into `cross.txt`.
3. Unpack Mesa's source in an empty folder and stay there. The build folder must be `b/k`, because its
   place relative to the source ends up in the driver.

```sh
export PYTHONHASHSEED=0
meson setup b/k mesa-25.2.8 --cross-file cross.txt --buildtype=release -Db_ndebug=true -Dplatforms=x11 \
  -Dvulkan-drivers=freedreno -Dgallium-drivers= -Dfreedreno-kmds=kgsl -Dopengl=false \
  -Dgles1=disabled -Dgles2=disabled -Degl=disabled -Dglx=disabled -Dgbm=disabled \
  -Dglvnd=disabled -Dllvm=disabled -Dvideo-codecs= -Dbuild-tests=false -Dlibunwind=disabled \
  -Dstrip=true -Dprefix=/usr
ninja -C b/k src/freedreno/isa/encode.h src/freedreno/registers/adreno/a6xx.xml.h
patch -p1 -d b/k < order.patch
ninja -C b/k src/freedreno/vulkan/libvulkan_freedreno.so
aarch64-linux-gnu-strip -o libvulkan_freedreno.so b/k/src/freedreno/vulkan/libvulkan_freedreno.so
```

The result has the checksum above. This was done on 26 December 2026 in a new folder, with the source from the
archive of `cargo xtask sources`, on the machine that had made the driver.

`order.patch` changes no source of Mesa. Two of Mesa's generators write some lines of a header in a
random order, a different one in every run. The patch puts the same lines into the order they had when the bundled driver was
built. Without it the driver works the same, but is not identical byte for byte.
