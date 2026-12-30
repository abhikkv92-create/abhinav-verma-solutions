set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
WT_PATH="$ORCA_HOME/orca/workspaces/f-{{SLUG}}/{{WT_NAME}}"
TMP=$(mktemp -d /tmp/factory-prompt-XXXXXX)
trap 'rm -rf "$TMP"' EXIT
base64 -d <<'B64_PROMPT_{{NONCE}}' > "$TMP/prompt.txt"
{{PROMPT_B64}}
B64_PROMPT_{{NONCE}}
PROMPT=$(cat "$TMP/prompt.txt")
set +e
OUT=$(worker-ide agent launch --json --agent opencode --model {{MODEL}} --worktree "path:$WT_PATH" --prompt "$PROMPT" 2>&1)
RC=$?
set -e
echo "===BEGIN_{{NONCE}}==="
echo "RC:$RC"
printf '%s\n' "$OUT"
echo "===END_{{NONCE}}==="
