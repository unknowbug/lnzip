#!/usr/bin/env bash
# 构建解压后端：7-Zip 26.06 官方源码 + 我们的 C 接口层 → 单个 lib7z.so
#
#   bash scripts/build-7zip.sh
#
# 产出：vendor/7zip-build/lib7z.so（随 deb 安装到 /usr/lib/lnzip/lib7z.so）
#
# 为什么一定要"同一个 .so"：7-Zip 的 BSTR/UString/COM 运行时是它自己实现的，
# 把 shim 单独编译再和 .so 互相传字符串会跨模块释放堆内存 → 段错误（实测）。
# 把 shim 编进同一个模块，堆与 vtable 只有一份，才安全。
set -euo pipefail
cd "$(dirname "$0")/.."
VER="${LNZIP_7ZIP_VER:-26.06}"
export LNZIP_7ZIP_VER="$VER"
bash scripts/fetch-7zip.sh

BUNDLE="vendor/7zip/CPP/7zip/Bundles/Format7zF"
OBJ="$BUNDLE/b/g"
SHIM=crates/lnzip-core/csrc/seven_shim.cpp
OUT=vendor/7zip-build

INC=(-Ivendor/7zip -D_FILE_OFFSET_BITS=64 -D_LARGEFILE_SOURCE)
echo "==> 编译接口层"
g++ -std=c++17 -O2 -fPIC -DZ7_EXTERNAL_CODECS -DLZ_WITH_7ZIP_MODULE "${INC[@]}" \
    -c "$SHIM" -o /tmp/lnzip-seven-shim.o

echo "==> 编译 7-Zip 缺少的支撑对象（FileStreams 不在 bundle 里）"
[ -f /tmp/lnzip-FileStreams.o ] || \
  g++ -std=c++17 -O2 -fPIC "${INC[@]}" -c vendor/7zip/CPP/7zip/Common/FileStreams.cpp -o /tmp/lnzip-FileStreams.o

echo "==> 链接 lib7z.so"
g++ -shared -fPIC -o "$OUT/lib7z.so" "$OBJ"/*.o /tmp/lnzip-seven-shim.o /tmp/lnzip-FileStreams.o \
    -lpthread -ldl
ls -la "$OUT/lib7z.so" | awk '{print "==> 产出 "$9"（"$5" 字节）"}'
