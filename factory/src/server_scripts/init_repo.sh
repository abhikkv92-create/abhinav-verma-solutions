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
  mkdir -p "$REPO/docs"
  base64 -d <<'B64_DESIGN_{{NONCE}}' > "$REPO/docs/DESIGN.md"
{{DESIGN_B64}}
B64_DESIGN_{{NONCE}}
  base64 -d <<'B64_ACCEPT_{{NONCE}}' > "$REPO/docs/ACCEPT.md"
{{ACCEPT_B64}}
B64_ACCEPT_{{NONCE}}
  base64 -d <<'B64_PAGE_{{NONCE}}' > "$REPO/docs/page.html"
{{PAGE_B64}}
B64_PAGE_{{NONCE}}
  git -C "$REPO" add docs/DESIGN.md docs/ACCEPT.md docs/page.html
  git -C "$REPO" commit -m "factory: initial design docs" >/dev/null
fi
echo "===BEGIN_{{NONCE}}==="
echo "OK"
echo "===END_{{NONCE}}==="
