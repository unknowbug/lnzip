#!/usr/bin/env bash
# 安装本地 git 钩子：没有主人明确放行，任何 push 都会被拒绝。
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p .git/hooks
cat > .git/hooks/pre-push <<'HOOK'
#!/usr/bin/env bash
# 规则：改完只在本机构建 + dpkg 安装，等主人用过并说「可以了」才允许推送。
if [ "${LNZIP_RELEASE_OK:-0}" != "1" ]; then
  echo "❌ 拒绝推送：按约定，先本机构建 + sudo dpkg -i 让主人试用；"
  echo "   主人确认后执行： LNZIP_RELEASE_OK=1 git push origin main"
  exit 1
fi
exit 0
HOOK
chmod +x .git/hooks/pre-push
echo "已安装 .git/hooks/pre-push（无 LNZIP_RELEASE_OK=1 时拒绝推送）"
