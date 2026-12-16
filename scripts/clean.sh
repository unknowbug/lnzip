#!/usr/bin/env bash
# 清理工作区（保留 release 产物，便于继续打包）
#
# 为什么保留 release：`scripts/build-deb.sh` 直接用它，删了要重新编译 1~2 分钟。
# 这里只清"可再生成且体积大"的东西：debug 构建、打包暂存、7-Zip 中间目标文件。
set -euo pipefail
cd "$(dirname "$0")/.."

before=$(du -sh . 2>/dev/null | cut -f1)

# 1) debug 构建（平时只用 cargo test，重新生成 ~15s）
rm -rf target/debug
# 2) 打包暂存（build-deb.sh 的 staging）
rm -rf target/deb
# 3) 7-Zip 构建中间产物（保留最终 lib7z.so，它是运行/打包必需品）
if [ -d vendor/7zip ]; then
  find vendor/7zip -name '*.o' -delete 2>/dev/null || true
fi
# 4) 归档/修复产生的临时副本（safe_fs 命名空间之外的自家缓存放这里）
if [ -n "${HOME:-}" ] && [ "$HOME" != "/" ] && [ -d "$HOME/.cache/lnzip" ]; then
  rm -rf -- "$HOME/.cache/lnzip" 2>/dev/null || true
fi

after=$(du -sh . 2>/dev/null | cut -f1)
echo "工作区：$before → $after"
echo "保留：target/release（打包用）、vendor/7zip-build/lib7z.so（运行/打包用）"
