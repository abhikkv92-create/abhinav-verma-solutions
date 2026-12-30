set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
WT_PATH="$ORCA_HOME/orca/workspaces/f-{{SLUG}}/{{WT_NAME}}"
worker-ide terminal close --worktree "path:$WT_PATH" --all --json >/dev/null
set +e
AFTER=$(worker-ide terminal list --worktree "path:$WT_PATH" --limit 200 --json 2>&1)
RC=$?
set -e
AFTER_B64=$(printf '%s' "$AFTER" | base64 | tr -d '\n')
echo "===BEGIN_{{NONCE}}==="
echo "RC:$RC"
echo "LIST_B64:$AFTER_B64"
echo "===END_{{NONCE}}==="
