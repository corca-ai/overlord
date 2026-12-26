#!/bin/sh
# Install and run the local Qwen3-ASR (MLX) voice server on this Mac (127.0.0.1:7379).
#
#   scripts/install-voice.sh                      # install venv + LaunchAgent (Qwen/Qwen3-ASR-1.7B)
#   scripts/install-voice.sh --speaker            # also install speechbrain for optional voiceprint filtering
#   scripts/install-voice.sh --model Qwen/Qwen3-ASR-0.6B
#   scripts/install-voice.sh --uninstall
set -eu

MODEL=${OVERLORD_VOICE_MODEL:-Qwen/Qwen3-ASR-1.7B}
LISTEN=${OVERLORD_VOICE_LISTEN:-127.0.0.1:7379}
LABEL=${OVERLORD_VOICE_LABEL:-dev.overlord.voice}
UNINSTALL=0
SPEAKER=0

while [ $# -gt 0 ]; do
  case "$1" in
    -h|--help)
      sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    --uninstall) UNINSTALL=1 ;;
    --speaker) SPEAKER=1 ;;
    --model) shift; MODEL=$1 ;;
    --listen) shift; LISTEN=$1 ;;
    *) echo "unknown option: $1" >&2; exit 1 ;;
  esac
  shift
done

VOICE_DIR="$HOME/.local/share/overlord/voice"
VENV="$VOICE_DIR/venv"
SERVER="$VOICE_DIR/voice-server.py"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
DOMAIN="gui/$(id -u)"

if [ "$UNINSTALL" = 1 ]; then
  launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
  rm -f "$PLIST"
  rm -rf "$VOICE_DIR"
  echo "overlord voice server uninstalled"
  exit 0
fi

command -v uv >/dev/null 2>&1 || { echo "uv not found (brew install uv)" >&2; exit 1; }
command -v ffmpeg >/dev/null 2>&1 || { echo "ffmpeg not found (brew install ffmpeg)" >&2; exit 1; }

cd "$(dirname "$0")/.."
mkdir -p "$VOICE_DIR" "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
install -m 755 scripts/voice-server.py "$SERVER"

if [ ! -x "$VENV/bin/python" ]; then
  uv venv --python 3.12 "$VENV"
fi
uv pip install --python "$VENV/bin/python" --quiet mlx-qwen3-asr
if [ "$SPEAKER" = 1 ]; then
  uv pip install --python "$VENV/bin/python" --quiet speechbrain
fi

cat > "$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$LABEL</string>
  <key>ProgramArguments</key>
  <array>
    <string>$VENV/bin/python</string>
    <string>$SERVER</string>
    <string>--listen</string><string>$LISTEN</string>
    <string>--model</string><string>$MODEL</string>
  </array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key><string>/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:/usr/bin:/bin</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardErrorPath</key><string>$HOME/Library/Logs/overlord-voice.log</string>
</dict>
</plist>
EOF

launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
# Unloading may still be under way when loading is first tried.
tries=0
until launchctl bootstrap "$DOMAIN" "$PLIST" 2>/dev/null; do
  tries=$((tries + 1))
  [ "$tries" -lt 40 ] || { echo "cannot load $PLIST" >&2; exit 1; }
  sleep 0.25
done
echo "overlord voice server installed ($MODEL on http://$LISTEN)"
