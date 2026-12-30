set -eu
BASE="${SELLBIRD_URL:-http://127.0.0.1:5555}"
KEY_FILE="${SELLBIRD_KEY_FILE:-$HOME/salesbot/data/agent-token}"
if [ ! -r "$KEY_FILE" ]; then
  printf '===BEGIN_{{NONCE}}===\nSTATUS:0\nERR:no_key\n===END_{{NONCE}}===\n'
  exit 0
fi
KEY=$(tr -d '\r\n' < "$KEY_FILE")
TMP_BODY=$(mktemp)
TMP_RESP=$(mktemp)
trap 'rm -f "$TMP_BODY" "$TMP_RESP"' EXIT

BODY_B64='{{BODY_B64}}'
if [ -n "$BODY_B64" ]; then
  printf '%s' "$BODY_B64" | base64 -d > "$TMP_BODY"
  CODE=$(
    printf 'header = "Authorization: Bearer %s"\nheader = "Content-Type: application/json"\n' "$KEY" \
    | curl -sS --max-time {{CURL_MAX_TIME}} -X '{{METHOD}}' --config - --data-binary @"$TMP_BODY" -o "$TMP_RESP" -w '%{http_code}' "${BASE}{{PATH}}" \
    || echo 0
  )
else
  CODE=$(
    printf 'header = "Authorization: Bearer %s"\n' "$KEY" \
    | curl -sS --max-time {{CURL_MAX_TIME}} -X '{{METHOD}}' --config - -o "$TMP_RESP" -w '%{http_code}' "${BASE}{{PATH}}" \
    || echo 0
  )
fi
B64=$(base64 -w 0 "$TMP_RESP" 2>/dev/null || base64 "$TMP_RESP" | tr -d '\n')
printf '===BEGIN_{{NONCE}}===\nSTATUS:%s\nBODY_B64:%s\n===END_{{NONCE}}===\n' "$CODE" "$B64"
