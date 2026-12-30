set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
REPO="$ORCA_HOME/repos/f-{{SLUG}}"
WT_NAME={{WT_NAME}}
BASE={{BASE}}
WT_PARENT="$ORCA_HOME/orca/workspaces/f-{{SLUG}}"
WT_EXPECTED="$WT_PARENT/$WT_NAME"
worker-ide repo add --path "$REPO" --json >/dev/null
if [ ! -d "$WT_EXPECTED" ]; then
  worker-ide worktree create --name "$WT_NAME" --repo "path:$REPO" --no-parent --base-branch "$BASE" --setup skip --json >/dev/null
fi
WT_PATH=$(git -C "$REPO" worktree list --porcelain | awk '/^worktree /{print substr($0, 10)}' | grep -Fx "$WT_EXPECTED" | head -n1 || true)
if [ -z "$WT_PATH" ]; then
  WT_PATH="$WT_EXPECTED"
fi
case "$WT_PATH" in
  "$WT_PARENT/"*) ;;
  *)
    echo "===BEGIN_{{NONCE}}==="
    echo "ERR:worktree path outside expected folder"
    echo "===END_{{NONCE}}==="
    exit 0
    ;;
esac
if [ ! -d "$WT_PATH" ]; then
  echo "===BEGIN_{{NONCE}}==="
  echo "ERR:worktree directory missing after create"
  echo "===END_{{NONCE}}==="
  exit 0
fi
HEAD_SHA=$(git -C "$WT_PATH" rev-parse HEAD 2>/dev/null || true)
echo "===BEGIN_{{NONCE}}==="
echo "PATH:$WT_PATH"
echo "HEAD:$HEAD_SHA"
echo "===END_{{NONCE}}==="
