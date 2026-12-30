set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
WT_PATH="$ORCA_HOME/orca/workspaces/f-{{SLUG}}/{{WT_NAME}}"
set +e
OUT=$(worker-ide terminal list --worktree "path:$WT_PATH" --limit 200 --json 2>&1)
RC=$?
set -e
echo "===BEGIN_{{NONCE}}==="
echo "RC:$RC"
printf '%s\n' "$OUT"
echo "===END_{{NONCE}}==="
