#!/usr/bin/env bash
set -euo pipefail

BROWSER="${1:-chrome}"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
HOST_NAME="com.icyperson.youtube_ai_translator_direct"

case "$BROWSER" in
  chrome) HOST_DIR="$CONFIG_HOME/google-chrome/NativeMessagingHosts" ;;
  chromium) HOST_DIR="$CONFIG_HOME/chromium/NativeMessagingHosts" ;;
  *) echo "Usage: $0 [chrome|chromium]" >&2; exit 2 ;;
esac

rm -f -- "$HOST_DIR/$HOST_NAME.json"
rm -f -- "$HOME/.local/lib/ytfa-direct-host/ytfa-direct-host"
rmdir --ignore-fail-on-non-empty "$HOME/.local/lib/ytfa-direct-host" 2>/dev/null || true
echo "[ytfa] Native Messaging host registration removed for $BROWSER."
