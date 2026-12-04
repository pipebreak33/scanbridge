#!/bin/sh
# Builds the Windows program on a Mac: needs rustup's x86_64-pc-windows-gnu target and mingw-w64.
set -e
cd "$(dirname "$0")"
TC="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
export CARGO_TARGET_I686_PC_WINDOWS_GNU_LINKER=i686-w64-mingw32-gcc
export PATH="$TC:$PATH"
# The Remote Desktop plugin and the scanner driver (32-bit for 32-bit Office/Access, 64-bit for
# the rest) first: the program carries them inside.
(cd rdp-plugin && "$TC/cargo" build --release --target x86_64-pc-windows-gnu)
(cd twain-ds && "$TC/cargo" build --release --target x86_64-pc-windows-gnu && \
  CARGO_TARGET_I686_PC_WINDOWS_GNU_RUSTFLAGS="-C panic=abort" "$TC/cargo" build --release --target i686-pc-windows-gnu)
"$TC/cargo" build --release --target x86_64-pc-windows-gnu
mkdir -p dist/windows
cp target/x86_64-pc-windows-gnu/release/scanbridge.exe dist/windows/ScanBridge.exe
cp rdp-plugin/target/x86_64-pc-windows-gnu/release/scanbridge_rdp.dll dist/windows/scanbridge_rdp.dll
echo "dist/windows/ScanBridge.exe"
