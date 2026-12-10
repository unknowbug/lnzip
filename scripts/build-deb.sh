#!/usr/bin/env bash
# 打 .deb：cargo 构建 → 组装文件树 → dpkg-deb 打包 → 校验
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"

VER="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
ARCH="$(dpkg --print-architecture)"
PKG="lnzip_${VER}-1_${ARCH}"
OUT="$here/dist"
STAGE="$here/target/deb/$PKG"

echo "==> 构建解压后端 lib7z.so（7-Zip 26.06 + 接口层）"
if [ ! -f vendor/7zip-build/lib7z.so ]; then
  bash scripts/build-7zip.sh
fi

echo "==> 构建 release 二进制"
cargo build --release --locked 2>/dev/null || cargo build --release

echo "==> 组装 $STAGE"
rm -rf "$STAGE"
mkdir -p "$STAGE/DEBIAN" \
         "$STAGE/usr/bin" \
         "$STAGE/usr/share/applications" \
         "$STAGE/usr/share/doc/lnzip" \
         "$STAGE/usr/share/man/man1" \
         "$STAGE/usr/share/icons/hicolor/scalable/apps" \
         "$STAGE/usr/lib/lnzip"

install -m 0755 target/release/lnzip "$STAGE/usr/bin/lnzip"
install -m 0644 vendor/7zip-build/lib7z.so "$STAGE/usr/lib/lnzip/lib7z.so"
install -m 0644 assets/lnzip.desktop        "$STAGE/usr/share/applications/lnzip.desktop"
install -m 0644 assets/lnzip-extract.desktop "$STAGE/usr/share/applications/lnzip-extract.desktop"
install -m 0644 assets/lnzip.svg             "$STAGE/usr/share/icons/hicolor/scalable/apps/lnzip.svg"
for s in 16 24 32 48 64 128 256; do
  d="$STAGE/usr/share/icons/hicolor/${s}x${s}/apps"
  mkdir -p "$d"
  install -m 0644 "assets/icons/lnzip-$s.png" "$d/lnzip.png"
done
install -m 0644 packaging/lnzip.1 "$STAGE/usr/share/man/man1/lnzip.1"
gzip -9n "$STAGE/usr/share/man/man1/lnzip.1"

DOC="$STAGE/usr/share/doc/lnzip"
mkdir -p "$DOC"
install -m 0644 LICENSE "$DOC/copyright"
install -m 0644 README.md "$DOC/README.md"
install -m 0644 packaging/debian/changelog "$DOC/changelog"
gzip -9n "$DOC/changelog"

SIZE="$(du -sk --exclude=DEBIAN "$STAGE" | cut -f1)"
# 版本号与 Installed-Size 都从真源生成，避免 control 里的硬编码漂移
sed -e "s/@INSTALLED_SIZE@/$SIZE/" \
    -e "s/^Version: .*/Version: ${VER}-1/" \
    packaging/debian/control > "$STAGE/DEBIAN/control"
install -m 0755 packaging/debian/postinst "$STAGE/DEBIAN/postinst"
install -m 0755 packaging/debian/postrm   "$STAGE/DEBIAN/postrm"

echo "==> dpkg-deb 打包"
mkdir -p "$OUT"
dpkg-deb --root-owner-group -Zxz --build "$STAGE" "$OUT/$PKG.deb" >/dev/null

echo "==> 校验"
dpkg-deb --info "$OUT/$PKG.deb" | sed -n '1,12p'
echo "--- 内容 ---"
dpkg-deb --contents "$OUT/$PKG.deb" | awk '{print $6}' | sed '/^$/d'
echo
echo "产物：$OUT/$PKG.deb（$(du -h "$OUT/$PKG.deb" | cut -f1)）"
