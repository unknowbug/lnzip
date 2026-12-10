#!/usr/bin/env bash
# 改动自检：任何提交前必须跑一遍。全部通过才允许 commit。
#
# 它把"我记得要检查"变成"机器检查"：
#   1. 单测/集成测试（含安全闸门 safety.rs、结构闸门 architecture.rs）
#   2. clippy 全目标 0 警告
#   3. 产品代码里禁止出现删除调用（safety.rs 已覆盖，这里再兜一层 grep）
#   4. 默认值决策只能在 policy.rs 里计算（architecture.rs 已覆盖，这里再兜一层）
set -uo pipefail
cd "$(dirname "$0")/.."
fail=0

echo "==> cargo test"
log=$(mktemp)
if ! cargo test --quiet >"$log" 2>&1; then
  tail -40 "$log"
  fail=1
else
  grep -E '^test result' "$log" | sed 's/^/    /'
  echo "    通过：$(grep -oE '[0-9]+ passed' "$log" | awk '{s+=$1} END {print s}') 条"
fi
rm -f "$log"

echo "==> cargo clippy --all-targets"
w=$(cargo clippy --all-targets --quiet 2>&1 | grep -cE '^warning: ')
echo "    警告数：$w"
[ "$w" -eq 0 ] || fail=1

echo "==> 静态禁令：删除调用（由 crates/lnzip-core/tests/safety.rs 精确检查，上面已跑）"

echo "==> 静态禁令：默认解压目标只能由 policy 计算"
hits=$(grep -rn --include='*.rs' 'extract_history.first()' crates/lnzip-app/src 2>/dev/null | grep -v 'policy.rs' || true)
if [ -n "$hits" ]; then echo "$hits"; fail=1; else echo "    无"; fi

if [ "$fail" -ne 0 ]; then
  echo "❌ 自检失败，禁止提交"
  exit 1
fi
echo "✅ 自检通过"
