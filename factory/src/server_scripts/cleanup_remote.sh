set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
REPO="$ORCA_HOME/repos/f-{{SLUG}}"
WT_PARENT="$ORCA_HOME/orca/workspaces/f-{{SLUG}}"
HOLDING="$ORCA_HOME/factory-holding"
REMAINING=""
TERM_LINES=""
if [ -d "$WT_PARENT" ]; then
  for wt in "$WT_PARENT"/*; do
    [ -d "$wt" ] || continue
    worker-ide terminal close --worktree "path:$wt" --all --json >/dev/null 2>&1 || true
    set +e
    AFTER=$(worker-ide terminal list --worktree "path:$wt" --limit 200 --json 2>&1)
    LRC=$?
    set -e
    AFTER_B64=$(printf '%s' "$AFTER" | base64 | tr -d '\n')
    TERM_LINES="${TERM_LINES}TERM_LIST:${wt}:${LRC}:${AFTER_B64}
"
    worker-ide worktree rm --worktree "path:$wt" --force --json >/dev/null 2>&1 || true
    if [ -d "$wt" ] && [ -d "$REPO/.git" ]; then
      git -C "$REPO" worktree remove --force "$wt" >/dev/null 2>&1 || true
    fi
    if [ -d "$wt" ]; then
      REMAINING="${REMAINING}worktree($wt) "
    fi
  done
  rmdir "$WT_PARENT" 2>/dev/null || true
fi
if [ "{{REJECTED}}" = "1" ] && [ -d "$REPO" ]; then
  mkdir -p "$HOLDING"
  DEST="$HOLDING/f-{{SLUG}}-{{DATE}}"
  if [ -e "$DEST" ]; then
    DEST="$HOLDING/f-{{SLUG}}-{{DATE}}-{{NONCE}}"
  fi
  mv "$REPO" "$DEST"
  if [ -d "$REPO" ]; then
    REMAINING="${REMAINING}repo($REPO) "
  fi
fi
echo "===BEGIN_{{NONCE}}==="
if [ -n "$TERM_LINES" ]; then
  printf '%s' "$TERM_LINES"
fi
if [ -z "$REMAINING" ]; then
  echo "OK"
else
  echo "REMAINING:$REMAINING"
fi
echo "===END_{{NONCE}}==="
