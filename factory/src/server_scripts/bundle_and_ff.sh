set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
REPO="$ORCA_HOME/repos/f-{{SLUG}}"
TMP=$(mktemp -d /tmp/factory-bundle-XXXXXX)
trap 'rm -rf "$TMP"' EXIT
# main is checked out here, so it is moved with a fast-forward; the builder's own git hooks never run.
git -C "$REPO" -c core.hooksPath=/dev/null merge --ff-only {{SHA}} >/dev/null
git -C "$REPO" bundle create "$TMP/repo.bundle" main >/dev/null
BUNDLE_B64=$(base64 < "$TMP/repo.bundle" | tr -d '\n')
echo "===BEGIN_{{NONCE}}==="
echo "BUNDLE_B64:$BUNDLE_B64"
echo "===END_{{NONCE}}==="
