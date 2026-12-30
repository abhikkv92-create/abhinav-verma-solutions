set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
REPO="$ORCA_HOME/repos/f-{{SLUG}}"
WT_PATH="$ORCA_HOME/orca/workspaces/f-{{SLUG}}/{{WT_NAME}}"
if [ -d "$WT_PATH" ]; then
  worker-ide worktree rm --worktree "path:$WT_PATH" --force --json >/dev/null 2>&1 || true
  if [ -d "$WT_PATH" ] && [ -d "$REPO/.git" ]; then
    git -C "$REPO" worktree remove --force "$WT_PATH" >/dev/null 2>&1 || true
  fi
fi
echo "===BEGIN_{{NONCE}}==="
if [ -d "$WT_PATH" ]; then
  echo "REMAINING:$WT_PATH"
else
  echo "OK"
fi
echo "===END_{{NONCE}}==="
