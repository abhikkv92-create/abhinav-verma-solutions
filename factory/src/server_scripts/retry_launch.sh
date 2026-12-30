set -euo pipefail
set +e
OUT=$(worker-ide agent launch --json --retry-launch {{OP_ID}} 2>&1)
RC=$?
set -e
echo "===BEGIN_{{NONCE}}==="
echo "RC:$RC"
printf '%s\n' "$OUT"
echo "===END_{{NONCE}}==="
