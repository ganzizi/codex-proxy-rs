#!/usr/bin/env bash
# 合并上游 main。只有页面 404 或 git 明确报仓库不存在才算失联。
# 临时网络错误只让本次任务失败，不发失联 issue。
set -euo pipefail

: "${UPSTREAM_SLUG:=zyycn/codex-proxy-rs}"
: "${UPSTREAM_BRANCH:=main}"
: "${ISSUE_TITLE:=[upstream-offline] ${UPSTREAM_SLUG} 已失联}"

export GIT_TERMINAL_PROMPT=0
export GIT_MERGE_AUTOEDIT=no

git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"

upstream_url="https://github.com/${UPSTREAM_SLUG}.git"
page_url="https://github.com/${UPSTREAM_SLUG}"
if git remote get-url upstream >/dev/null 2>&1; then
  git remote set-url upstream "$upstream_url"
else
  git remote add upstream "$upstream_url"
fi

page_code="$(curl -sS -o /dev/null -L --max-time 20 -w '%{http_code}' "$page_url" || true)"
page_code="${page_code:-000}"
echo "upstream_http=${page_code}"

offline_issue_number() {
  gh issue list --state open --limit 100 --json number,title \
    | jq -r --arg title "$ISSUE_TITLE" '[.[] | select(.title == $title)][0].number // empty'
}

write_offline_body() {
  cat > /tmp/upstream-offline.md <<EOF
定时同步无法访问上游仓库 \`${UPSTREAM_SLUG}\`。

- 检测时间：$(date -u +%Y-%m-%dT%H:%M:%SZ)
- 页面：${page_url}
- HTTP 状态：${page_code}

上游可能已删除或已改为私有。本仓库已停止合并，并保留最后一次成功同步的代码。部署端仍从本 fork 拉取，不会因为上游失联而中断。

上游恢复后，下一次成功同步会关闭这条 issue。
EOF
}

report_offline() {
  local number status
  number="$(offline_issue_number)" || return $?
  if [ -n "$number" ]; then
    echo "offline issue already open: #${number}"
    return 0
  fi
  write_offline_body || return $?
  gh issue create --title "$ISSUE_TITLE" --body-file /tmp/upstream-offline.md
  status=$?
  if [ "$status" -ne 0 ]; then
    return "$status"
  fi
  return 10
}

finish_offline() {
  local status=0
  set +e
  report_offline
  status=$?
  set -e
  if [ "$status" -eq 0 ]; then
    exit 0
  fi
  if [ "$status" -eq 10 ]; then
    exit 1
  fi
  exit "$status"
}

close_offline_issue() {
  local number
  number="$(offline_issue_number)"
  if [ -z "$number" ]; then
    return 0
  fi
  gh issue comment "$number" --body "上游已恢复，自动同步已继续。检测时间：$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  gh issue close "$number" --reason completed
  echo "closed offline issue #${number}"
}

if [ "$page_code" = "404" ]; then
  finish_offline
fi
if [ "$page_code" != "200" ]; then
  echo "upstream page HTTP ${page_code}; not treating it as deleted"
  exit 1
fi

if ! git fetch --prune upstream "$UPSTREAM_BRANCH" >/tmp/upstream-fetch.out 2>/tmp/upstream-fetch.err; then
  if grep -qiE 'Repository not found|not found' /tmp/upstream-fetch.err; then
    page_code="404"
    finish_offline
  fi
  cat /tmp/upstream-fetch.err
  exit 1
fi

keep_fork_workflows() {
  git checkout ORIG_HEAD -- .github/workflows 2>/dev/null || true
  local added="" path=""
  added="$(git diff --name-only --diff-filter=A ORIG_HEAD -- .github/workflows || true)"
  if [ -n "$added" ]; then
    while IFS= read -r path; do
      [ -n "$path" ] || continue
      git rm -f -- "$path"
    done <<< "$added"
  fi
}

if git merge-base --is-ancestor "upstream/${UPSTREAM_BRANCH}" HEAD; then
  echo "fork already contains upstream/${UPSTREAM_BRANCH}"
else
  if ! git merge --no-ff --no-commit --no-edit "upstream/${UPSTREAM_BRANCH}"; then
    unmerged="$(git diff --name-only --diff-filter=U || true)"
    other="$(printf '%s\n' "$unmerged" | grep -v '^\.github/workflows/' || true)"
    if [ -z "$unmerged" ] || [ -n "$other" ]; then
      git merge --abort || true
      echo "merge conflict; fork left unchanged"
      exit 1
    fi
    while IFS= read -r path; do
      [ -n "$path" ] || continue
      if git cat-file -e "ORIG_HEAD:$path" 2>/dev/null; then
        git checkout --ours -- "$path"
        git add -- "$path"
      else
        git rm -f -- "$path"
      fi
    done <<< "$unmerged"
  fi
  keep_fork_workflows
  if git diff --cached --quiet && git diff --quiet; then
    git merge --abort || true
    echo "upstream changes were only workflow files; fork left unchanged"
  else
    git commit --no-edit
    if ! git push origin "HEAD:${UPSTREAM_BRANCH}"; then
      echo "push failed; remote fork left unchanged"
      exit 1
    fi
    echo "merged upstream/${UPSTREAM_BRANCH}"
  fi
fi

close_offline_issue
