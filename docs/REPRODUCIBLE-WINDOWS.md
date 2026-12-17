# Reproducible node programs (Windows)

Lock it for Windows ships three programs it did not write, in `node\`. Each is
built from public source so that anyone can build it again and get the same
bytes. Lock it checks each file's SHA-256 before it starts it.

| Program | Source | SHA-256 (stripped, as shipped) |
|---|---|---|
| `zakurad.exe` | Zakura v1.10.0 (`01625f5a6801f764e83125d24d3645422e7009b1`), `--features sprout` | `8bcfc50586f64802e69b928c974fe09d0fbb5c134e535118b64ea9904464c93e` |
| `zainod.exe` | Zaino 0.12.0 (tag `zainod-0.12.0`, `daf93adb955dee6ad62e40df4d5da5a32a72d161`) + `zaino-patches/0001`–`0004` | `699506cd53535288c9d5cd05c4e4beffd687907a3604fd53db59dc7411450640` |
| `arti.exe` | crates.io `arti@2.8.0`, `--locked`, features `onion-service-cli-extra,onion-service-service,static-sqlite` | `2380b1568ca4c6b8f21d035a35451167fc1aedb2055a510563b3cb7f24d73730` |

## What was tested (12 Dec 2026; zakurad 1.10.0 on 14 Dec 2026; zainod 0.12.0 on 17 Dec 2026)

Each program was built twice on the same machine, in two folders whose paths
differ in length (`…/ra/a` and `…/repro-second-folder-with-a-longer-path/b`).
The stripped results were byte-for-byte identical, and contain no build path.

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
