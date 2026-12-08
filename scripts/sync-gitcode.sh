#!/usr/bin/env bash
# 把本仓库镜像同步到 GitCode（AtomGit）。
#
# 用法：
#   scripts/sync-gitcode.sh                 # 自动选认证方式，镜像推送 main + 全部 tag
#   scripts/sync-gitcode.sh --dry-run       # 只显示会推哪些 refs
#   scripts/sync-gitcode.sh --ssh           # 强制走 SSH
#   scripts/sync-gitcode.sh --https         # 强制走 HTTPS + 令牌
#   scripts/sync-gitcode.sh --set-remote    # 顺便把 remote "gitcode" 记到 .git/config
#
# 认证（二选一）：
#   1) SSH：把 ~/.ssh/id_*.pub 加到 GitCode → 设置 → SSH 公钥
#   2) HTTPS 令牌：export GITCODE_USER=<用户名> GITCODE_TOKEN=<访问令牌>
#
# 说明：
#   * 推送 heads 与 tags 两个命名空间（配 --force --prune），远程的 branches/tags
#     会与本地完全一致；不用 --mirror 是为了避免把 refs/remotes/* 也推上去。
#   * 令牌只出现在这一次 push 的命令行里，不会写进 .git/config。
#   * 本脚本不改动本地任何提交，只做推送。
set -euo pipefail

REPO_OWNER="${GITCODE_OWNER:-xiao19881026}"
REPO_NAME="${GITCODE_REPO:-lnzip}"
HTTPS_URL="${GITCODE_REMOTE:-https://gitcode.com/${REPO_OWNER}/${REPO_NAME}.git}"
SSH_URL="${GITCODE_SSH_REMOTE:-git@gitcode.com:${REPO_OWNER}/${REPO_NAME}.git}"

MODE="auto"      # auto | ssh | https
DRY=0
SET_REMOTE=0
REMOTE_NAME="gitcode"

for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY=1 ;;
    --ssh) MODE="ssh" ;;
    --https) MODE="https" ;;
    --set-remote) SET_REMOTE=1 ;;
    -h|--help) sed -n '2,22p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "未知参数: $arg（--help 看用法）" >&2; exit 2 ;;
  esac
done

cd "$(dirname "$0")/.."

if ! git rev-parse --git-dir >/dev/null 2>&1; then
  echo "这里不是 git 仓库：$(pwd)" >&2
  exit 1
fi
if [ -n "$(git status --porcelain)" ]; then
  echo "⚠️  工作区有未提交的改动（不影响推送，但推上去的是已提交内容）"
fi

ssh_ok() {
  # 成功横幅形如 "Hi <user>! You've successfully authenticated" / "Welcome"；
  # "Permission denied (publickey)" 是失败，不能算通。
  local out
  out="$(timeout 15 ssh -o BatchMode=yes -o StrictHostKeyChecking=accept-new \
        -o ConnectTimeout=10 -T git@gitcode.com 2>&1 || true)"
  if printf '%s' "$out" | grep -qiE 'permission denied|publickey'; then
    return 1
  fi
  printf '%s' "$out" | grep -qiE 'successfully authenticated|welcome|hi [a-z0-9_-]+' || return 1
}

https_ok() {
  [ -n "${GITCODE_TOKEN:-}" ] && [ -n "${GITCODE_USER:-}" ]
}

echo "==> 目标仓库：${REPO_OWNER}/${REPO_NAME}"
echo "==> 本地分支：$(git branch --show-current 2>/dev/null || echo '(detached)')  提交数：$(git rev-list --count --all)  tag：$(git tag | wc -l)"

if [ "$DRY" = "1" ]; then
  echo "==> [dry-run] 将要镜像推送的 refs："
  git for-each-ref --format='    %(refname:short)  %(objectname:short)' refs/heads refs/tags
  echo "==> [dry-run] git push --force --prune → ${HTTPS_URL}（heads + tags，认证方式：${MODE}）"
  exit 0
fi

if [ "$MODE" = "auto" ]; then
  if ssh_ok; then
    MODE="ssh"
  elif https_ok; then
    MODE="https"
  else
    cat >&2 <<'EOF'
❌ 没有可用的 GitCode 认证。二选一：

  方式 A（推荐，一次配置长期有效）
    1. ssh-keygen -t ed25519 -C "you@example.com"     # 若还没有密钥
    2. 把 ~/.ssh/id_ed25519.pub 的内容贴到：
       GitCode → 设置 → SSH 公钥
    3. 密钥文件名不是默认那三个（id_rsa/id_ed25519/id_ecdsa）时，
       必须在 ~/.ssh/config 里显式指定，否则 ssh 根本不会拿它去试：
         Host gitcode.com
             HostName gitcode.com
             User git
             IdentityFile ~/.ssh/<你的密钥>
             IdentitiesOnly yes
    4. 重跑本脚本

  方式 B（令牌）
    1. GitCode → 设置 → 访问令牌 → 新建（勾选仓库读写）
    2. export GITCODE_USER=<你的用户名> GITCODE_TOKEN=<令牌>
    3. 重跑本脚本
EOF
    exit 2
  fi
fi
echo "==> 认证方式：${MODE}"

if [ "$SET_REMOTE" = "1" ]; then
  url="$HTTPS_URL"; [ "$MODE" = "ssh" ] && url="$SSH_URL"
  if git remote | grep -qx "$REMOTE_NAME"; then
    git remote set-url "$REMOTE_NAME" "$url"
  else
    git remote add "$REMOTE_NAME" "$url"
  fi
  echo "==> 已记录 remote ${REMOTE_NAME} → ${url}"
fi

case "$MODE" in
  ssh) TARGET="$SSH_URL" ;;
  https)
    if ! https_ok; then
      echo "❌ --https 需要环境变量 GITCODE_USER 与 GITCODE_TOKEN" >&2
      exit 2
    fi
    # 令牌只用于这一次 push，不落盘
    TARGET="https://${GITCODE_USER}:${GITCODE_TOKEN}@${HTTPS_URL#https://}"
    ;;
esac

echo "==> 推送中…"
# 不用 --mirror：它会把 refs/remotes/origin/main 之类也当成待推 ref（GitCode 上会多出怪 ref）。
# 显式指定 heads + tags 两个命名空间，配 --prune 达到同样的镜像效果。
set +e
git push --force --prune "$TARGET" \
    '+refs/heads/*:refs/heads/*' \
    '+refs/tags/*:refs/tags/*' 2>&1 | sed -E 's#https://[^@/]+@#https://***@#g'
rc=${PIPESTATUS[0]}
set -e

if [ "$rc" -ne 0 ]; then
  cat >&2 <<EOF
❌ 推送失败（git 退出码 ${rc}）。常见原因：
   · 认证失败：SSH 公钥没加到 GitCode，或令牌没有仓库写权限
   · 目标仓库还不存在：先在 https://gitcode.com 上创建 ${REPO_OWNER}/${REPO_NAME}（空仓库即可）
   · 网络：公司网络可能拦截 gitcode.com 的 22 端口，改用 --https
EOF
  exit "$rc"
fi

echo "✅ 同步完成：https://gitcode.com/${REPO_OWNER}/${REPO_NAME}"
echo "   （本地 $(git rev-list --count --all) 个提交、$(git tag | wc -l) 个 tag 已镜像）"
