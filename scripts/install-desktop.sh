#!/usr/bin/env bash
# 把 Lnzip 注册成档案文件的「打开方式」/右键候选（Deepin、GNOME、KDE 通用的 XDG 做法）
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
target="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$target"
sed "s|^Exec=lnzip|Exec=$here/target/release/lnzip|" \
  "$here/assets/lnzip-extract.desktop" > "$target/lnzip-extract.desktop"
update-desktop-database "$target" 2>/dev/null || true
echo "已安装：$target/lnzip-extract.desktop"
echo "之后在文件管理器里对 .7z/.zip/.rar 右键「打开方式」即可选「Lnzip 解压」，解压时若档案加密会弹出口令框（含历史下拉与密码管理）。"
