#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"

VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n1)"
if [[ -z "$VERSION" ]]; then
  echo "Could not read version from Cargo.toml" >&2
  exit 1
fi

cargo build --release --target x86_64-unknown-linux-musl

STAGE="$(mktemp -d)"
chmod 0755 "$STAGE"
trap 'rm -rf "$STAGE"' EXIT

install -d -m 0755 \
  "$STAGE/DEBIAN" \
  "$STAGE/usr/bin" \
  "$STAGE/usr/lib/systemd/user" \
  "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor/scalable/apps"

install -m 0755 target/x86_64-unknown-linux-musl/release/factory "$STAGE/usr/bin/factory"
install -m 0644 pkg/factory.service "$STAGE/usr/lib/systemd/user/factory.service"
install -m 0644 pkg/factory.desktop "$STAGE/usr/share/applications/factory.desktop"
install -m 0644 pkg/factory.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/factory.svg"

cat > "$STAGE/DEBIAN/control" <<EOF
Package: factory
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: amd64
Maintainer: Software Factory <factory@localhost>
Description: Software Factory local engine and control app
 Static Rust binary, user systemd service, and desktop entry.
 Run 'factory setup' as your normal user to enable and start the service.
EOF

OUT="factory_${VERSION}_amd64.deb"
dpkg-deb --build --root-owner-group "$STAGE" "$OUT"
echo "Built $OUT"
