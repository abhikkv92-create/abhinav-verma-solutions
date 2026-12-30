set -eu
URL=$(printf '%s' '{{URL_B64}}' | base64 -d)
RC=0
timeout 2400 "$HOME/salesbot/.venv/bin/salesbot" train --max-pages 30 "$URL" >/dev/null 2>&1 || RC=$?
printf '===BEGIN_{{NONCE}}===\nRC:%d\n===END_{{NONCE}}===\n' "$RC"
