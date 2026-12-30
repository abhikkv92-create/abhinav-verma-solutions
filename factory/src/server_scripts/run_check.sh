set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
TMP=$(mktemp -d /tmp/factory-check-XXXXXX)
cleanup() {
  if [ -n "{{SLUG}}" ] && [ -d "$TMP/work" ]; then
    git -C "$ORCA_HOME/repos/f-{{SLUG}}" worktree remove --force "$TMP/work" >/dev/null 2>&1 || true
  fi
  rm -rf "$TMP"
}
trap cleanup EXIT
base64 -d <<'B64_CHECK_{{NONCE}}' > "$TMP/check.sh"
{{CHECK_B64}}
B64_CHECK_{{NONCE}}
if [ "{{MODE}}" = "empty" ]; then
  mkdir -p "$TMP/work"
else
  git -C "$ORCA_HOME/repos/f-{{SLUG}}" worktree add --detach "$TMP/work" {{SHA}} >/dev/null 2>&1
fi
set +e
OUT=$(cd "$TMP/work" && timeout 900 unshare -rn env -i PATH="$ORCA_HOME/.local/node22/bin:/usr/local/bin:/usr/bin:/bin" HOME="$TMP" bash "$TMP/check.sh" 2>&1)
RC=$?
set -e
FAILS=$(printf '%s\n' "$OUT" | grep -E '^FAIL [0-9]+$' || true)
echo "===BEGIN_{{NONCE}}==="
echo "EXIT:$RC"
if [ -n "$FAILS" ]; then
  printf '%s\n' "$FAILS"
fi
echo "===END_{{NONCE}}==="
