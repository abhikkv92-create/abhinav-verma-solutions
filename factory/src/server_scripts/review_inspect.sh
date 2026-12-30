set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
WT_PATH="$ORCA_HOME/orca/workspaces/f-{{SLUG}}/{{WT_NAME}}"
set +e
DIFF_OUT=$(git -C "$WT_PATH" diff --name-only {{BASE_SHA}}..{{HEAD_SHA}} 2>/dev/null)
DIFF_RC=$?
REV_OUT=$(git -C "$WT_PATH" show {{HEAD_SHA}}:REVIEW.md 2>/dev/null)
REV_RC=$?
set -e
FILES_B64=$(printf '%s' "$DIFF_OUT" | base64 | tr -d '\n')
REVIEW_B64=$(printf '%s' "$REV_OUT" | base64 | tr -d '\n')
echo "===BEGIN_{{NONCE}}==="
echo "DIFF_RC:$DIFF_RC"
echo "FILES_B64:$FILES_B64"
echo "REV_RC:$REV_RC"
echo "REVIEW_B64:$REVIEW_B64"
echo "===END_{{NONCE}}==="
