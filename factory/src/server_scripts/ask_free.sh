set -euo pipefail
ORCA_HOME={{ORCA_HOME}}
TMP=$(mktemp -d /tmp/factory-ask-XXXXXX)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/work" "$TMP/xdg/opencode"
cat <<'CFG_EOF' > "$TMP/xdg/opencode/opencode.json"
{"$schema":"https://opencode.ai/config.json","enabled_providers":["opencode"],"share":"disabled","autoupdate":false,"permission":{"*":"deny","read":{"*":"deny","*.md":"allow"},"webfetch":"allow","websearch":"allow"}}
CFG_EOF
base64 -d <<'B64_PROMPT_{{NONCE}}' > "$TMP/prompt.txt"
{{PROMPT_B64}}
B64_PROMPT_{{NONCE}}
PROMPT=$(cat "$TMP/prompt.txt")
# The web tool can open any address, also inside the home network. Everything goes through this
# door: only https to a public address, and it connects to the very address it checked.
cat <<'DOOR_EOF' > "$TMP/door.py"
import ipaddress, select, socket, socketserver, sys

class Door(socketserver.StreamRequestHandler):
    timeout = 30

    def handle(self):
        parts = self.rfile.readline(4096).decode("latin-1").split()
        while self.rfile.readline(8192).strip():
            pass
        try:
            if len(parts) < 2 or parts[0] != "CONNECT":
                raise PermissionError
            host, port = parts[1].rsplit(":", 1)
            ip = socket.getaddrinfo(host, 443, socket.AF_INET, socket.SOCK_STREAM)[0][4][0]
            addr = ipaddress.ip_address(ip)
            if port != "443" or not addr.is_global or addr.is_multicast:
                raise PermissionError
            out = socket.create_connection((ip, 443), 15)
        except (OSError, ValueError):
            self.wfile.write(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            return
        with out:
            self.wfile.write(b"HTTP/1.1 200 OK\r\n\r\n")
            pair = {self.connection: out, out: self.connection}
            while True:
                ready = select.select(list(pair), [], [], 600)[0]
                if not ready:
                    return
                for side in ready:
                    data = side.recv(65536)
                    if not data:
                        return
                    pair[side].sendall(data)

class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True

with Server(("127.0.0.1", 0), Door) as server:
    with open(sys.argv[1], "w") as f:
        f.write(f"{server.server_address[1]}\n")
    server.serve_forever()
DOOR_EOF
python3 -I "$TMP/door.py" "$TMP/port" 2>/dev/null &
DOOR=$!
trap 'kill "$DOOR" 2>/dev/null; rm -rf "$TMP"' EXIT
for _ in $(seq 50); do [ -s "$TMP/port" ] && break; sleep 0.1; done
[ -s "$TMP/port" ] || { echo "the web door did not start" >&2; exit 1; }
DOOR_URL="http://127.0.0.1:$(cat "$TMP/port")"
unset NO_PROXY no_proxy ALL_PROXY all_proxy
export HTTP_PROXY="$DOOR_URL" HTTPS_PROXY="$DOOR_URL" http_proxy="$DOOR_URL" https_proxy="$DOOR_URL"
set +e
# The free models refuse to answer when "read" is fully off (opencode issue 51241). So it may read .md
# files in its own empty work folder; everything outside that folder is denied by "*".
cd "$TMP/work"
XDG_CONFIG_HOME="$TMP/xdg" timeout 300 "$ORCA_HOME/.opencode/bin/opencode" run --print-logs --log-level ERROR -m {{MODEL}} -- "$PROMPT" </dev/null >"$TMP/out" 2>"$TMP/err" &
ASK=$!
# opencode retries a refusal silently for many minutes: stop at the first one, the next model is better.
while kill -0 "$ASK" 2>/dev/null; do
  if grep -q "Free usage" "$TMP/err"; then
    kill "$ASK" 2>/dev/null
    break
  fi
  sleep 1
done
wait "$ASK"
RC=$?
cd /
set -e
OUT_B64=$(base64 < "$TMP/out" | tr -d '\n')
ERR_B64=$(base64 < "$TMP/err" | tr -d '\n')
echo "===BEGIN_{{NONCE}}==="
echo "RC:$RC"
echo "OUT_B64:$OUT_B64"
echo "ERR_B64:$ERR_B64"
echo "===END_{{NONCE}}==="
