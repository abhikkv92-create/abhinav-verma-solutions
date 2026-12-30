set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
REPO="$ORCA_HOME/repos/f-{{SLUG}}"
mkdir -p "$ORCA_HOME/repos"
if [ ! -d "$REPO/.git" ]; then
  git init -b main "$REPO" >/dev/null 2>&1 || { git init "$REPO" >/dev/null 2>&1 && git -C "$REPO" checkout -b main >/dev/null 2>&1; }
  git -C "$REPO" config user.name "Factory"
  git -C "$REPO" config user.email "factory@local"
fi
if ! git -C "$REPO" rev-parse --verify HEAD >/dev/null 2>&1; then
  TMP=$(mktemp -d /tmp/factory-seed-XXXXXX)
  trap 'rm -rf "$TMP"' EXIT
  base64 -d <<'B64_SNAP_{{NONCE}}' > "$TMP/snap.tar.gz"
{{SNAPSHOT_B64}}
B64_SNAP_{{NONCE}}
  tar -xzf "$TMP/snap.tar.gz" -C "$REPO"
  rm -rf "$REPO/.git.bak" 2>/dev/null || true
  mkdir -p "$REPO/.factory"
  base64 -d <<'B64_DESIGN_{{NONCE}}' > "$REPO/.factory/DESIGN.md"
{{DESIGN_B64}}
B64_DESIGN_{{NONCE}}
  base64 -d <<'B64_ACCEPT_{{NONCE}}' > "$REPO/.factory/ACCEPT.md"
{{ACCEPT_B64}}
B64_ACCEPT_{{NONCE}}
  base64 -d <<'B64_PAGE_{{NONCE}}' > "$REPO/.factory/page.html"
{{PAGE_B64}}
B64_PAGE_{{NONCE}}
  git -C "$REPO" -c core.hooksPath=/dev/null add -A
  git -C "$REPO" -c core.hooksPath=/dev/null commit --allow-empty -m "factory: initial snapshot" >/dev/null
fi
SEED_SHA=$(git -C "$REPO" rev-parse HEAD)
echo "===BEGIN_{{NONCE}}==="
echo "SEED_SHA:$SEED_SHA"
echo "===END_{{NONCE}}==="
