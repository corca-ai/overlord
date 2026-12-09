#!/bin/sh
# Fast parallel build + deploy to all hosts (from args, OVERLORD_HOSTS, or ~/.config/overlord/hosts.env; default: current host).
# Streams compressed binary over a single SSH connection and restarts the user service (LaunchAgent via
# kickstart, or systemd user unit). Every host must share the build host's OS and architecture.
#
#   scripts/deploy.sh                 # build UI + release binary, then deploy in parallel
#   scripts/deploy.sh --extensions    # also mirror ~/.config/overlord/extensions/ (excludes secrets)
#   OVERLORD_SKIP_BUILD=1 scripts/deploy.sh
#   scripts/deploy.sh host-a host-b   # deploy to specific hosts
set -eu

SYNC_EXTENSIONS=0
HOST_ARGS=""
for arg in "$@"; do
  if [ "$arg" = "--extensions" ]; then
    SYNC_EXTENSIONS=1
  else
    HOST_ARGS="$HOST_ARGS $arg"
  fi
done
HOST_ARGS=${HOST_ARGS# }

_env_hosts=${OVERLORD_HOSTS:-}
_env_label=${OVERLORD_LABEL:-}
# shellcheck source=/dev/null
[ -f "$HOME/.config/overlord/hosts.env" ] && . "$HOME/.config/overlord/hosts.env"
[ -n "$_env_hosts" ] && OVERLORD_HOSTS=$_env_hosts
[ -n "$_env_label" ] && OVERLORD_LABEL=$_env_label

cd "$(dirname "$0")/.."
LOCAL_HOST=$(hostname -s)
HOSTS=${HOST_ARGS:-${OVERLORD_HOSTS:-"$LOCAL_HOST"}}
BIN_SRC="target/release/overlord"
LABEL=${OVERLORD_LABEL:-dev.overlord.daemon}

if [ "${OVERLORD_SKIP_BUILD:-}" != 1 ]; then
  npm run build
  cargo build --release
fi

[ -x "$BIN_SRC" ] || { echo "missing $BIN_SRC" >&2; exit 1; }

# Defined once and sent to remote hosts as text, so both ends restart the same way.
# shellcheck disable=SC2016
RESTART_FN='restart_service() { if command -v launchctl >/dev/null 2>&1; then launchctl kickstart -k "gui/$(id -u)/$1"; else systemctl --user restart "$1.service"; fi; }'
eval "$RESTART_FN"

deploy_one() {
  host=$1
  if [ "$host" = "$LOCAL_HOST" ]; then
    mkdir -p "$HOME/.local/bin"
    install -m 755 "$BIN_SRC" "$HOME/.local/bin/overlord"
    restart_service "$LABEL"
    echo "[$host] deployed (local)"
  else
    if [ "$SYNC_EXTENSIONS" = 1 ] && [ -d "$HOME/.config/overlord/extensions" ]; then
      COPYFILE_DISABLE=1 tar -C "$HOME/.config/overlord" -czf - extensions | ssh -o ConnectTimeout=5 -o BatchMode=yes "$host" \
        "/bin/sh -eu -c 'mkdir -p \"\$HOME/.config/overlord\" && tmp=\$(mktemp -d \"\$HOME/.config/overlord/.ext-sync.XXXXXX\") && tar -C \"\$tmp\" -xzf - && rm -rf \"\$HOME/.config/overlord/extensions\" && mv \"\$tmp/extensions\" \"\$HOME/.config/overlord/extensions\" && rmdir \"\$tmp\"'"
    fi
    gzip -1 < "$BIN_SRC" | ssh -o ConnectTimeout=5 -o BatchMode=yes "$host" \
      "/bin/sh -eu -c '$RESTART_FN; mkdir -p \"\$HOME/.local/bin\" && tmp=\$(mktemp \"\$HOME/.local/bin/overlord.XXXXXX\") && { gunzip > \"\$tmp\" && chmod 755 \"\$tmp\" && mv -f \"\$tmp\" \"\$HOME/.local/bin/overlord\" || { rm -f \"\$tmp\"; exit 1; }; } && restart_service \"\$1\"' _ '$LABEL'"
    if [ "$SYNC_EXTENSIONS" = 1 ] && [ -d "$HOME/.config/overlord/extensions" ]; then
      echo "[$host] deployed + synced extensions"
    else
      echo "[$host] deployed"
    fi
  fi
}

pids=""
for h in $HOSTS; do
  deploy_one "$h" &
  pids="$pids $!"
done

fail=0
for pid in $pids; do
  wait "$pid" || fail=1
done
exit "$fail"
