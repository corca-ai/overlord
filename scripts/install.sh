#!/bin/sh
# Build and install overlord on this host as a user service (macOS LaunchAgent or Linux systemd user unit),
# exposed tailnet-only via `tailscale serve`.
#
#   scripts/install.sh                  # binary + user service + tailscale serve
#   scripts/install.sh --no-statusline  # skip configuring Claude Code quota statusline
#   scripts/install.sh --hooks          # legacy alias; hooks are no longer needed
#   scripts/install.sh --uninstall
#
# Env: OVERLORD_HOSTS (Tailscale names; default: this host, or from ~/.config/overlord/hosts.env),
#      OVERLORD_PORT (public, default 7377), OVERLORD_LOCAL_PORT (default 7378),
#      OVERLORD_LABEL (LaunchAgent label / systemd unit name, default dev.overlord.daemon),
#      OVERLORD_SKIP_BUILD=1 (use existing target/release/overlord),
#      OVERLORD_ALLOWED_LOGINS, OVERLORD_PROXY_UID, OVERLORD_FILE_ROOTS (limits passed on to the daemon; see SECURITY.md),
#      OVERLORD_REVERSE_LINKS (hosts that cannot dial the others; the same on every host, see SECURITY.md)
set -eu

if [ "${1:-}" = "-h" ] || [ "${1:-}" = "--help" ]; then
  sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'
  exit 0
fi

_env_hosts=${OVERLORD_HOSTS:-}
_env_port=${OVERLORD_PORT:-}
_env_local_port=${OVERLORD_LOCAL_PORT:-}
_env_label=${OVERLORD_LABEL:-}
_env_logins=${OVERLORD_ALLOWED_LOGINS:-}
_env_proxy_uid=${OVERLORD_PROXY_UID:-}
_env_file_roots=${OVERLORD_FILE_ROOTS:-}
_env_reverse_links=${OVERLORD_REVERSE_LINKS:-}
# shellcheck source=/dev/null
[ -f "$HOME/.config/overlord/hosts.env" ] && . "$HOME/.config/overlord/hosts.env"
[ -n "$_env_hosts" ] && OVERLORD_HOSTS=$_env_hosts
[ -n "$_env_port" ] && OVERLORD_PORT=$_env_port
[ -n "$_env_local_port" ] && OVERLORD_LOCAL_PORT=$_env_local_port
[ -n "$_env_label" ] && OVERLORD_LABEL=$_env_label
[ -n "$_env_logins" ] && OVERLORD_ALLOWED_LOGINS=$_env_logins
[ -n "$_env_proxy_uid" ] && OVERLORD_PROXY_UID=$_env_proxy_uid
[ -n "$_env_file_roots" ] && OVERLORD_FILE_ROOTS=$_env_file_roots
[ -n "$_env_reverse_links" ] && OVERLORD_REVERSE_LINKS=$_env_reverse_links

TS=$(command -v tailscale || true)
for c in /opt/homebrew/bin/tailscale /usr/local/bin/tailscale /Applications/Tailscale.app/Contents/MacOS/Tailscale; do
  [ -n "$TS" ] && break
  [ -x "$c" ] && TS=$c
done
tailscale() { "$TS" "$@"; }

cd "$(dirname "$0")/.."
PORT=${OVERLORD_PORT:-7377}
LOCAL_PORT=${OVERLORD_LOCAL_PORT:-7378}
BIN="$HOME/.local/bin/overlord"
LABEL=${OVERLORD_LABEL:-dev.overlord.daemon}
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
DOMAIN_TARGET="gui/$(id -u)"
OS=$(uname -s)
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
UNIT="$UNIT_DIR/$LABEL.service"

# Text as an XML property list and a quoted systemd value take it.
xml_text() { printf %s "$1" | sed 's/&/\&amp;/g; s/</\&lt;/g; s/>/\&gt;/g'; }
unit_text() { printf %s "$1" | sed 's/\\/\\\\/g; s/"/\\"/g; s/%/%%/g'; }

remove_service() {
  if [ "$OS" = Linux ]; then
    systemctl --user disable --now "$LABEL.service" 2>/dev/null || true
    rm -f "$UNIT"
    systemctl --user daemon-reload 2>/dev/null || true
  else
    launchctl bootout "$DOMAIN_TARGET/$LABEL" 2>/dev/null || true
    rm -f "$PLIST"
  fi
}

# $1: `--peer NAME=URL` arguments. Logs go to the journal: journalctl --user -u "$LABEL"
install_systemd_unit() {
  mkdir -p "$UNIT_DIR"
  # KillMode=process: tmux servers started from Overlord must survive a daemon restart.
  # PATH is the installing shell's (with % escaped for systemd) so agent CLIs are found.
  cat > "$UNIT" <<EOF
[Unit]
Description=Overlord dashboard daemon

[Service]
ExecStart="$(unit_text "$BIN")" daemon --name $NAME --listen 127.0.0.1:$LOCAL_PORT$1
Environment="PATH=$(unit_text "$PATH")"$UNIT_ENV
Restart=always
RestartSec=1
KillMode=process

[Install]
WantedBy=default.target
EOF
  systemctl --user daemon-reload
  systemctl --user enable "$LABEL.service"
  systemctl --user restart "$LABEL.service"
  [ "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)" = yes ] ||
    echo "overlord: stops at logout unless lingering is enabled: loginctl enable-linger" >&2
}

if [ "${1:-}" = "--uninstall" ]; then
  # A status line that cannot be restored must not leave the daemon installed.
  if [ -x "$BIN" ]; then
    "$BIN" install-quota-statusline --uninstall ||
      echo "overlord: Claude status line not restored; check ~/.claude/settings.json" >&2
  fi
  remove_service
  [ -n "$TS" ] && tailscale serve --https="$PORT" off 2>/dev/null || true
  [ -x "$BIN" ] && "$BIN" install-hooks --uninstall || true
  [ -x "$BIN" ] && "$BIN" install-pi-link --uninstall || true
  rm -f "$BIN"
  echo "uninstalled"
  exit 0
fi

[ -n "$TS" ] || { echo "tailscale CLI not found" >&2; exit 1; }

BIN_SRC="target/release/overlord"
if [ -x "./overlord" ] && [ ! -d "src" ]; then
  BIN_SRC="./overlord"
  OVERLORD_SKIP_BUILD=1
fi

if [ "${OVERLORD_SKIP_BUILD:-}" != 1 ]; then
  command -v tmux >/dev/null 2>&1 || [ -x /opt/homebrew/bin/tmux ] || [ -x /usr/local/bin/tmux ] || { echo "tmux not found (install it with your package manager, e.g.: brew install tmux)" >&2; exit 1; }
  command -v npm >/dev/null 2>&1 || { echo "npm not found (install Node.js, e.g.: brew install node)" >&2; exit 1; }
  command -v cargo >/dev/null 2>&1 || { echo "cargo not found (install Rust via https://rustup.rs)" >&2; exit 1; }
  # UI: Svelte + strict TypeScript, bundled by Vite and embedded into the binary.
  # Node is a build-time dependency only; hosts receiving a copied binary need none.
  npm ci --ignore-scripts --no-audit --no-fund
  npm run build
  cargo build --release
fi
NO_STATUSLINE=0
for arg in "$@"; do
  [ "$arg" = "--no-statusline" ] && NO_STATUSLINE=1
done

mkdir -p "$(dirname "$BIN")"
install -m 755 "$BIN_SRC" "$BIN"
if [ "$NO_STATUSLINE" != 1 ]; then
  # Settings that cannot be read are the user's to repair, and no reason to go without the daemon.
  "$BIN" install-quota-statusline ||
    echo "overlord: Claude Code status line not configured" >&2
fi

STATUS=$(tailscale status --json --peers=false 2>/dev/null || true)
SUFFIX=$(printf '%s\n' "$STATUS" | sed -n 's/.*"MagicDNSSuffix": *"\([^"]*\)".*/\1/p' | head -1)
[ -n "$SUFFIX" ] || { echo "cannot determine tailnet MagicDNS suffix" >&2; exit 1; }

# Peers know this host by its Tailscale name, which need not be the computer's own name. The daemon must
# go by the name in the list, or it takes its own entry for another host.
COMPUTER=$(hostname -s)
SELF=$(printf '%s\n' "$STATUS" | sed -n 's/.*"DNSName": *"\([^".]*\)\..*/\1/p' | head -1)
SELF=${SELF:-$COMPUTER}
HOSTS=${OVERLORD_HOSTS:-$SELF}
case " $HOSTS " in
  *" $COMPUTER "*) NAME=$COMPUTER ;;
  *) NAME=$SELF ;;
esac

# Access limits reach the daemon through its environment.
UNIT_ENV=""
PLIST_ENV=""
for setting in "OVERLORD_ALLOWED_LOGINS=${OVERLORD_ALLOWED_LOGINS:-}" "OVERLORD_PROXY_UID=${OVERLORD_PROXY_UID:-}" \
  "OVERLORD_FILE_ROOTS=${OVERLORD_FILE_ROOTS:-}" "OVERLORD_REVERSE_LINKS=${OVERLORD_REVERSE_LINKS:-}"; do
  [ -n "${setting#*=}" ] || continue
  UNIT_ENV="$UNIT_ENV
Environment=\"$(unit_text "$setting")\""
  PLIST_ENV="$PLIST_ENV<key>${setting%%=*}</key><string>$(xml_text "${setting#*=}")</string>"
done

PEER_ARGS=""
UNIT_PEER_ARGS=""
for h in $HOSTS; do
  PEER_ARGS="$PEER_ARGS
    <string>--peer</string><string>$h=https://$h.$SUFFIX:$PORT</string>"
  UNIT_PEER_ARGS="$UNIT_PEER_ARGS --peer $h=https://$h.$SUFFIX:$PORT"
done

if [ "$OS" = Linux ]; then
  install_systemd_unit "$UNIT_PEER_ARGS"
else
  mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
  cat > "$PLIST.new" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$LABEL</string>
  <key>ProgramArguments</key>
  <array>
    <string>$(xml_text "$BIN")</string><string>daemon</string>
    <string>--name</string><string>$NAME</string>
    <string>--listen</string><string>127.0.0.1:$LOCAL_PORT</string>$PEER_ARGS
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ProcessType</key><string>Standard</string>
  <key>AbandonProcessGroup</key><true/>
  <key>EnvironmentVariables</key><dict>$PLIST_ENV</dict>
  <key>StandardErrorPath</key><string>$(xml_text "$HOME")/Library/Logs/overlord.log</string>
</dict>
</plist>
EOF
  # A broken one must not take the place of the one that works.
  plutil -lint -s "$PLIST.new" >&2
  mv -f "$PLIST.new" "$PLIST"
  launchctl bootout "$DOMAIN_TARGET/$LABEL" 2>/dev/null || true
  # Unloading may still be under way when loading is first tried.
  tries=0
  until launchctl bootstrap "$DOMAIN_TARGET" "$PLIST" 2>/dev/null; do
    tries=$((tries + 1))
    [ "$tries" -lt 40 ] || { echo "cannot load $PLIST" >&2; exit 1; }
    sleep 0.25
  done
fi

# tailnet-only HTTPS (port 7377 cannot be used for Funnel)
tailscale serve --bg --https="$PORT" "http://127.0.0.1:$LOCAL_PORT" || {
  echo "tailscale serve failed — ensure MagicDNS and HTTPS Certificates are enabled in your Tailscale admin console" >&2
  [ "$OS" != Linux ] || echo "on Linux, also let your user configure it: sudo tailscale set --operator=\$USER" >&2
  exit 1
}

# Remove only our old hooks; other agent configuration is preserved and backed up.
"$BIN" install-hooks --uninstall
"$BIN" install-pi-link

echo "overlord: https://$SELF.$SUFFIX:$PORT"
