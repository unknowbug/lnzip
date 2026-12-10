#!/usr/bin/env bash
# 拉取并构建 7-Zip 官方源码为静态库（解压后端用）。
#   bash scripts/fetch-7zip.sh
# 结果：vendor/7zip-build/lib7z.a（同时保留源码在 vendor/7zip/）
set -euo pipefail
cd "$(dirname "$0")/.."
VER="${LNZIP_7ZIP_VER:-26.06}"
SHA="${LNZIP_7ZIP_SHA:-a4e374c8f864f51df48c2cfd0e1413ec3b2ea030deae852d6a655402ebb61ac4}"
URL="https://github.com/ip7z/7zip/releases/download/${VER}/7z${VER//./}-src.tar.xz"
# 26.06 → 7z2606
URL="https://github.com/ip7z/7zip/releases/download/${VER}/7z$(echo "$VER" | tr -d '.')-src.tar.xz"

mkdir -p vendor
if [ ! -d vendor/7zip ]; then
  echo "==> 下载 7-Zip $VER 源码"
  curl -fsSL -o vendor/7zip.tar.xz "$URL"
  echo "$SHA  vendor/7zip.tar.xz" | sha256sum -c -
  mkdir -p vendor/7zip
  tar xf vendor/7zip.tar.xz -C vendor/7zip --strip-components=1
fi
echo "==> 构建编解码库（gcc）"
cd vendor/7zip/CPP/7zip/Bundles/Format7zF
make -f ../../cmpl_gcc.mak -j"$(nproc)" >/tmp/lnzip-7zip-build.log 2>&1 || { tail -30 /tmp/lnzip-7zip-build.log; exit 1; }
cd - >/dev/null
mkdir -p vendor/7zip-build
ar rcs vendor/7zip-build/lib7z.a vendor/7zip/CPP/7zip/Bundles/Format7zF/b/g/*.o
ls -la vendor/7zip-build/lib7z.a | awk '{print "==> 静态库 "$5" 字节"}'
