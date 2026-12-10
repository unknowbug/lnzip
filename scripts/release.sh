#!/usr/bin/env bash
# 唯一合法的"推送/发版"入口。必须由主人明确放行：
#   LNZIP_RELEASE_OK=1 bash scripts/release.sh [tag]
# 不带参数＝只推送 main（不建 tag、不发 release）。
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${LNZIP_RELEASE_OK:-0}" != "1" ]; then
  echo "❌ 需要主人放行：LNZIP_RELEASE_OK=1 bash scripts/release.sh $*"
  exit 1
fi
export LNZIP_RELEASE_OK=1
ver=$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)".*/\1/')
echo "==> 自检"
bash scripts/audit.sh
echo "==> 推送 main"
git push origin main
if [ $# -ge 1 ]; then
  tag="$1"
  echo "==> 打 tag $tag 并发 release"
  git tag -a "$tag" -m "$tag" 2>/dev/null || true
  git push origin "$tag"
  bash scripts/build-deb.sh
  gh release create "$tag" dist/*.deb --title "$tag" --notes-file "${NOTES:-/dev/null}" --latest || \
    gh release upload "$tag" dist/*.deb --clobber
fi
echo "==> 镜像 GitCode"
timeout 300 ./scripts/sync-gitcode.sh | tail -1
echo "✅ 完成"
