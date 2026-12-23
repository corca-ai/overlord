#!/bin/sh
# Fast parallel build + deploy to all hosts (from args, OVERLORD_HOSTS, or ~/.config/overlord/hosts.env; default: current host).
# Streams compressed binary over a single SSH connection and restarts the user service (LaunchAgent
# or systemd user unit). Every host must share the build host's OS and architecture, except that
# a Mac also builds for Macs with the other chip (once: rustup target add x86_64-apple-darwin).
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
LABEL=${OVERLORD_LABEL:-dev.overlord.daemon}
LOCAL_PLATFORM=$(uname -sm)
PLATFORMS=$(mktemp -d)
trap 'rm -rf "$PLATFORMS"' EXIT

# A binary for another chip installs without complaint and then never starts, so ask every host first.
for h in $HOSTS; do
  if [ "$h" = "$LOCAL_HOST" ]; then
    echo "$LOCAL_PLATFORM" > "$PLATFORMS/$h"
  else
    ssh -n -o ConnectTimeout=5 -o BatchMode=yes "$h" uname -sm > "$PLATFORMS/$h" &
  fi
done
wait

# $1: `uname -sm` of a host. Prints the Rust target to build for it, or `native`; fails if there is none.
target_for() {
  case "$LOCAL_PLATFORM:$1" in
    "$1:$1") echo native ;;
    "Darwin "*":Darwin arm64") echo aarch64-apple-darwin ;;
    "Darwin "*":Darwin x86_64") echo x86_64-apple-darwin ;;
    *) return 1 ;;
  esac
}

binary_for() {
  if [ "$1" = native ]; then echo target/release/overlord; else echo "target/$1/release/overlord"; fi
}

fail=0
READY=""
TARGETS=""
for h in $HOSTS; do
  platform=$(cat "$PLATFORMS/$h")
  if [ -z "$platform" ]; then
    echo "[$h] skipped: cannot connect" >&2
    fail=1
  elif target=$(target_for "$platform"); then
    READY="$READY $h=$target"
    case " $TARGETS " in *" $target "*) ;; *) TARGETS="$TARGETS $target" ;; esac
  else
    echo "[$h] skipped: $platform needs a binary that $LOCAL_PLATFORM cannot build" >&2
    fail=1
  fi
done
[ -n "$READY" ] || exit 1

if [ "${OVERLORD_SKIP_BUILD:-}" != 1 ]; then
  npm run build
  for t in $TARGETS; do
    if [ "$t" = native ]; then cargo build --release; else cargo build --release --target "$t"; fi
  done
fi
for t in $TARGETS; do
  [ -x "$(binary_for "$t")" ] || { echo "missing $(binary_for "$t")" >&2; exit 1; }
done

# Defined once and sent to remote hosts as text, so both ends restart the same way (no single quotes in it).
# macOS ties a service it started at login to the binary of that moment, and refuses the first start of
# another one. Loading the service again, rather than `kickstart`, lets go of that. What it leaves running
# (tmux) stays, by AbandonProcessGroup. Unloading may still be under way when loading is first tried.
# shellcheck disable=SC2016
RESTART_FN='restart_service() {
  if ! command -v launchctl >/dev/null 2>&1; then systemctl --user restart "$1.service"; return; fi
  domain="gui/$(id -u)"; plist="$HOME/Library/LaunchAgents/$1.plist"; tries=0
  [ -f "$plist" ] || { echo "$plist not found: run scripts/install.sh there first" >&2; return 1; }
  launchctl bootout "$domain/$1" 2>/dev/null || true
  until launchctl bootstrap "$domain" "$plist" 2>/dev/null; do
    tries=$((tries + 1))
    [ "$tries" -lt 40 ] || { echo "cannot load $plist" >&2; return 1; }
    sleep 0.25
  done
}'
eval "$RESTART_FN"

deploy_one() {
  host=$1
  bin=$2
  if [ "$host" = "$LOCAL_HOST" ]; then
    mkdir -p "$HOME/.local/bin"
    install -m 755 "$bin" "$HOME/.local/bin/overlord"
    restart_service "$LABEL"
    echo "[$host] deployed (local)"
  else
    if [ "$SYNC_EXTENSIONS" = 1 ] && [ -d "$HOME/.config/overlord/extensions" ]; then
      COPYFILE_DISABLE=1 tar -C "$HOME/.config/overlord" -czf - extensions | ssh -o ConnectTimeout=5 -o BatchMode=yes "$host" \
        "/bin/sh -eu -c 'mkdir -p \"\$HOME/.config/overlord\" && tmp=\$(mktemp -d \"\$HOME/.config/overlord/.ext-sync.XXXXXX\") && tar -C \"\$tmp\" -xzf - && rm -rf \"\$HOME/.config/overlord/extensions\" && mv \"\$tmp/extensions\" \"\$HOME/.config/overlord/extensions\" && rmdir \"\$tmp\"'"
    fi
    gzip -1 < "$bin" | ssh -o ConnectTimeout=5 -o BatchMode=yes "$host" \
      "/bin/sh -eu -c '$RESTART_FN; mkdir -p \"\$HOME/.local/bin\" && tmp=\$(mktemp \"\$HOME/.local/bin/overlord.XXXXXX\") && { gunzip > \"\$tmp\" && chmod 755 \"\$tmp\" && mv -f \"\$tmp\" \"\$HOME/.local/bin/overlord\" || { rm -f \"\$tmp\"; exit 1; }; } && restart_service \"\$1\"' _ '$LABEL'"
    if [ "$SYNC_EXTENSIONS" = 1 ] && [ -d "$HOME/.config/overlord/extensions" ]; then
      echo "[$host] deployed + synced extensions"
    else
      echo "[$host] deployed"
    fi
  fi
}

pids=""
for r in $READY; do
  deploy_one "${r%=*}" "$(binary_for "${r##*=}")" &
  pids="$pids $!"
done

for pid in $pids; do
  wait "$pid" || fail=1
done
exit "$fail"
