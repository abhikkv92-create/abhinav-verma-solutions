set -eu
active=$(systemctl is-active salesbot 2>/dev/null || true)
ver=""
if [ -f "$HOME/salesbot/pyproject.toml" ]; then
  ver=$(sed -n 's/^[[:space:]]*version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$HOME/salesbot/pyproject.toml" | head -n 1)
fi
printf '===BEGIN_{{NONCE}}===\nACTIVE:%s\nVERSION:%s\n===END_{{NONCE}}===\n' "$active" "$ver"
