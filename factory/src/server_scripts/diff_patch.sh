set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
REPO="$ORCA_HOME/repos/f-{{SLUG}}"
git -C "$REPO" -c core.hooksPath=/dev/null merge --ff-only {{SHA}} >/dev/null
PATCH_B64=$(git -C "$REPO" diff --binary {{SEED_SHA}}..{{SHA}} -- . ':!.factory' | base64 | tr -d '\n')
echo "===BEGIN_{{NONCE}}==="
echo "PATCH_B64:$PATCH_B64"
echo "===END_{{NONCE}}==="
