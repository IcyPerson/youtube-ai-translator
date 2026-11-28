#!/usr/bin/env bash
set -euo pipefail

usage() {
  echo "Usage: $0 <32-character-extension-id> [chrome|chromium]"
  exit 2
}

[[ ${1:-} =~ ^[a-p]{32}$ ]] || usage
EXTENSION_ID="$1"
BROWSER="${2:-chrome}"
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
HOST_NAME="com.icyperson.youtube_ai_translator_direct"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"

case "$BROWSER" in
  chrome) HOST_DIR="$CONFIG_HOME/google-chrome/NativeMessagingHosts" ;;
  chromium) HOST_DIR="$CONFIG_HOME/chromium/NativeMessagingHosts" ;;
  *) usage ;;
esac

command -v cargo >/dev/null 2>&1 || {
  echo "Rust/Cargo is required. Install Rust from https://rustup.rs/." >&2
  exit 1
}
command -v python3 >/dev/null 2>&1 || {
  echo "python3 is required to write the Native Messaging manifest." >&2
  exit 1
}

echo "[ytfa] Building direct network host..."
cargo build --release --manifest-path "$ROOT/Cargo.toml"

INSTALL_DIR="$HOME/.local/lib/ytfa-direct-host"
HOST_BIN="$INSTALL_DIR/ytfa-direct-host"
MANIFEST="$HOST_DIR/$HOST_NAME.json"

install -d -m 755 "$INSTALL_DIR" "$HOST_DIR"
install -m 755 "$ROOT/target/release/ytfa-direct-host" "$HOST_BIN"

python3 - "$HOST_BIN" "$EXTENSION_ID" "$MANIFEST" "$HOST_NAME" <<'PY'
import json
import sys
from pathlib import Path

binary, extension_id, manifest_path, host_name = sys.argv[1:]
manifest = {
    "name": host_name,
    "description": "Direct HTTP transport for Persian YouTube Translator",
    "path": str(Path(binary).resolve()),
    "type": "stdio",
    "allowed_origins": [f"chrome-extension://{extension_id}/"],
}
Path(manifest_path).write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
PY

chmod 755 "$HOST_BIN"
chmod 644 "$MANIFEST"

echo "[ytfa] Installed Native Messaging host: $MANIFEST"
echo "[ytfa] Reload the extension in $BROWSER://extensions."
