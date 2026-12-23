#!/usr/bin/env bash
# Builds dist/upn-bench-<version>-windows.zip on Linux.
# Requires the Rust target x86_64-pc-windows-gnu, gcc-mingw-w64-x86-64 and python3.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --target x86_64-pc-windows-gnu -p upn-bench

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name="upn-bench-$version-windows"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/$name/models" dist
cp target/x86_64-pc-windows-gnu/release/upn-bench.exe LICENSE Real-ESRGAN_LICENSE.txt \
  build/THIRD_PARTY_NOTICES.txt "$work/$name/"
# The engine of version 2.1.2, for comparison.
cp resources/win/bin/upscayl-bin.exe resources/win/bin/vcomp140.dll "$work/$name/"
cp models/realesr-animevideov3-x2.* resources/models/upscayl-standard-4x.* "$work/$name/models/"
# Windows editors expect a byte order mark and CRLF.
{ printf '\xef\xbb\xbf'; sed 's/$/\r/' crates/upn-bench/package/README.txt; } \
  >"$work/$name/はじめに.txt"
rm -f "dist/$name.zip"
(cd "$work" && python3 -m zipfile -c out.zip "$name")
mv "$work/out.zip" "dist/$name.zip"
sha256sum "dist/$name.zip"
