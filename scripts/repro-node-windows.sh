#!/bin/bash
# Builds one Windows node program twice, in two folders whose paths differ in
# length, and compares the stripped results byte for byte.
#   repro-build.sh zakurad|zainod|arti
# Reproducibility settings (also used for the shipped build):
#   - no PE timestamp (ld --no-insert-timestamp), so no changing checksum either
#   - every build path replaced by a fixed name (rustc --remap-path-prefix,
#     C/C++ -ffile-prefix-map): source, target, cargo home, Rust's own sources
set -u
PROG="${1:?usage: repro-build.sh zakurad|zainod|arti}"
EXP=/home/claude/exp
OUT=$EXP/repro/$PROG
LOG=$EXP/logs/70-repro-$PROG.log
mkdir -p "$OUT"
: > "$LOG"

case "$PROG" in
  zakurad) source $EXP/env-gnu.sh; SRC0=$EXP/zakura-next; BUILD=(cargo build --release --locked -p zakura --features sprout -Zbuild-std=std,panic_abort --target x86_64-pc-windows-gnu); BIN=zakurad.exe; STD="" ;;
  zainod)  source $EXP/env-gnu.sh; SRC0=$EXP/zp-verify; export SOURCE_DATE_EPOCH=1797440256 ZAINO_GIT_COMMIT_ID=daf93adb955dee6ad62e40df4d5da5a32a72d161 ZAINO_GIT_BRANCH=zainod-0.12.0 ZAINO_GIT_COMMIT_DATE=1797440256; BUILD=(cargo build --release --locked -p zainod -Zbuild-std=std,panic_abort --target x86_64-pc-windows-gnu); BIN=zainod.exe; STD="" ;;
  arti)    source $EXP/env-gnu.sh; SRC0=""; BIN=arti.exe; STD="" ;;
  *) echo "unknown $PROG"; exit 2 ;;
esac
export CXXSTDLIB_x86_64_pc_windows_gnu="static:-bundle=stdc++"
export LZMA_API_STATIC=1

build_in() {   # $1 = work folder
  local W="$1" SRC TGT
  rm -rf "$W"; mkdir -p "$W"
  TGT="$W/target"
  if [ -n "$SRC0" ]; then
    SRC="$W/src"
    (cd "$SRC0" && tar --exclude=./target -cf - .) | (mkdir -p "$SRC" && cd "$SRC" && tar -xf -)
  else
    SRC="$W/src"; mkdir -p "$SRC"
  fi
  local MAP="--remap-path-prefix=$SRC=/build/src --remap-path-prefix=$TGT=/build/target --remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=$EXP/rustsrc=/rust-src --remap-path-prefix=/usr/lib/rust-1.97=/rust"
  export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="$STD -C link-arg=-Wl,--no-insert-timestamp $MAP"
  local CMAP="-ffile-prefix-map=$SRC=/build/src -ffile-prefix-map=$TGT=/build/target -ffile-prefix-map=$CARGO_HOME=/cargo"
  export CFLAGS_x86_64_pc_windows_gnu="$CMAP" CXXFLAGS_x86_64_pc_windows_gnu="$CMAP"
  export CARGO_TARGET_DIR="$TGT"
  echo "== build in $W" >> "$LOG"
  if [ "$PROG" = arti ]; then
    (cd "$SRC" && time cargo install arti@2.9.0 --locked -Zbuild-std=std,panic_abort --target x86_64-pc-windows-gnu --root "$W/inst" \
       --features onion-service-cli-extra,onion-service-service,static-sqlite) >> "$LOG" 2>&1 || return 1
    cp "$W/inst/bin/$BIN" "$OUT/$(basename "$W").exe"
  else
    (cd "$SRC" && time "${BUILD[@]}") >> "$LOG" 2>&1 || return 1
    cp "$TGT/x86_64-pc-windows-gnu/release/$BIN" "$OUT/$(basename "$W").exe"
  fi
  rm -rf "$W"     # keep the disk free; only the program is kept
}

build_in $EXP/ra/a && build_in $EXP/repro-second-folder-with-a-longer-path/b || { echo "exit=1" >> "$LOG"; exit 1; }
# strip writes the PE timestamp, from SOURCE_DATE_EPOCH or else the clock, so it
# is fixed here: zakurad the source commit's time, zainod its SOURCE_DATE_EPOCH,
# arti the file time cargo gives every file in a .crate (1153704088).
case "$PROG" in
  zakurad) STRIP_EPOCH=$(git -C "$SRC0" log -1 --format=%ct) ;;
  zainod)  STRIP_EPOCH=$SOURCE_DATE_EPOCH ;;
  arti)    STRIP_EPOCH=1153704088 ;;
esac
for f in a b; do SOURCE_DATE_EPOCH=$STRIP_EPOCH x86_64-w64-mingw32-strip -o "$OUT/$f-stripped.exe" "$OUT/$f.exe"; done
sha256sum "$OUT"/*.exe >> "$LOG"
if cmp -s "$OUT/a-stripped.exe" "$OUT/b-stripped.exe"; then echo "SAME (stripped)" >> "$LOG"; else echo "DIFFERENT (stripped): $(cmp -l "$OUT/a-stripped.exe" "$OUT/b-stripped.exe" | wc -l) bytes" >> "$LOG"; fi
echo "exit=0" >> "$LOG"
