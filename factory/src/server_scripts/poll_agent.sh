set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
WT_PATH="$ORCA_HOME/orca/workspaces/f-{{SLUG}}/{{WT_NAME}}"
SHA=$(git -C "$WT_PATH" log -1 --format=%H 2>/dev/null || true)
SUBJ_B64=$(git -C "$WT_PATH" log -1 --format=%s 2>/dev/null | base64 | tr -d '\n' || true)
STATUS_B64=$(git -C "$WT_PATH" status --porcelain 2>/dev/null | base64 | tr -d '\n' || true)
MTIME=$(find "$WT_PATH" -maxdepth 4 -not -path '*/.git*' -printf '%T@\n' 2>/dev/null | sort -n | tail -n1 || true)
set +e
READ_OUT=$(worker-ide terminal read --terminal {{HANDLE}} --json 2>&1)
READ_RC=$?
LIST_OUT=$(worker-ide terminal list --worktree "path:$WT_PATH" --limit 200 --json 2>&1)
LIST_RC=$?
set -e
READ_B64=$(printf '%s' "$READ_OUT" | base64 | tr -d '\n')
LIST_B64=$(printf '%s' "$LIST_OUT" | base64 | tr -d '\n')
echo "===BEGIN_{{NONCE}}==="
echo "SHA:$SHA"
echo "SUBJ_B64:$SUBJ_B64"
echo "STATUS_B64:$STATUS_B64"
echo "MTIME:$MTIME"
echo "READ_RC:$READ_RC"
echo "READ_B64:$READ_B64"
echo "LIST_RC:$LIST_RC"
echo "LIST_B64:$LIST_B64"
echo "===END_{{NONCE}}==="
