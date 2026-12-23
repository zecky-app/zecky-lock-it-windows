# Reproducible node programs (Windows)

Lock it for Windows ships three programs it did not write, in `node\`. Each is
built from public source so that anyone can build it again and get the same
bytes. Lock it checks each file's SHA-256 before it starts it.

| Program | Source | SHA-256 (stripped, as shipped) |
|---|---|---|
| `zakurad.exe` | Zakura v1.11.0 (`5f14163830e7ba206fc3bbf087907541a69991f9`), `--features sprout` | `b38dc18e0ed4b5a815a605a146e392b7dbffe07a196c2047d4e8bb0e9fcdc345` |
| `zainod.exe` | Zaino 0.12.0 (tag `zainod-0.12.0`, `daf93adb955dee6ad62e40df4d5da5a32a72d161`) + `zaino-patches/0001`–`0004` | `699506cd53535288c9d5cd05c4e4beffd687907a3604fd53db59dc7411450640` |
| `arti.exe` | crates.io `arti@2.9.0` (crate sha256 `b82ab0706dc491be86057cea8831ac6ad373654cee6647399a4fa0c58d96fd5a`), `--locked`, features `onion-service-cli-extra,onion-service-service,static-sqlite` | `5803bb9ca6d4ced0de4e423c5c577fa26cac8932a1aac20de4ee1c7ad7931c26` |

## What was tested (12 Dec 2026; zainod 0.12.0 on 17 Dec 2026; arti 2.9.0 on 19-20 Dec 2026; zakurad 1.11.0 on 23 Dec 2026)

Each program was built twice on the same machine, in two folders whose paths
differ in length (`…/ra/a` and `…/repro-second-folder-with-a-longer-path/b`).
The stripped results were byte-for-byte identical, and contain no build path.

`strip` writes a PE timestamp: from `SOURCE_DATE_EPOCH` when set, otherwise the
clock. Since 20 Dec 2026 it is fixed per program (zakurad: the source commit's
time; zainod: its `SOURCE_DATE_EPOCH`; arti: 1153704088, the file time inside every
.crate). Before that, zakurad.exe 1.10.0 and arti.exe 2.8.0 carried the second they
were stripped, so a rebuild matched them only with that timestamp set by hand.

Not tested yet: a build on another machine by someone else. Until then, this is
"reproducible on our build machine across folders", not more.

## How

`scripts/repro-node-windows.sh zakurad|zainod|arti` does both builds and
compares them. The settings that make the result reproducible:

- `-C link-arg=-Wl,--no-insert-timestamp`: no PE timestamp (and so no changing
  checksum).
- `--remap-path-prefix` for the source, the target folder, the cargo home and
  Rust's own library sources; `-ffile-prefix-map` for C and C++ code.
- The standard library is built with the program (`-Zbuild-std=std,panic_abort`),
  so its paths are remapped too.
- `x86_64-w64-mingw32-strip` on the result; the stripped file is what ships.
- zainod only: `SOURCE_DATE_EPOCH=1797440256` (the commit time of `daf93adb`),
  `ZAINO_GIT_COMMIT_ID=daf93adb955dee6ad62e40df4d5da5a32a72d161`,
  `ZAINO_GIT_BRANCH=zainod-0.12.0`, `ZAINO_GIT_COMMIT_DATE=1797440256`. Zaino and its
  mimalloc otherwise stamp the build day and the git state into the program.
- zainod only: Zaino also stamps the login name of whoever builds it (`whoami`).
  Ours is `root`; build as a user named `root` to get the same bytes.

## Tools

- Ubuntu 24.04.5 LTS, cross-compiling to `x86_64-pc-windows-gnu`
- rustc 1.97.1 (`8bab26f4f 2026-07-14`), cargo 1.97.1, with `RUSTC_BOOTSTRAP=1`
  for `-Zbuild-std`
- gcc-mingw-w64-x86-64-posix 13.2.0-6ubuntu1+26.1, g++ the same,
  binutils-mingw-w64-x86-64 2.41.90.20240122-1ubuntu1+11.4,
  mingw-w64-x86-64-dev 11.0.1-3build1
- C++ standard library linked statically
  (`CXXSTDLIB_x86_64_pc_windows_gnu="static:-bundle=stdc++"`), `LZMA_API_STATIC=1`

The script expects the paths of our build machine (`/home/claude/exp/...`);
change `EXP` and the env files for your own.

## Not covered

- `Zecky Lock it.exe` itself and the installer are not reproducible yet.
- The installer and the portable zip are signed by their SHA256SUMS (with the
  release key), which proves they come from us, not what is inside them.
