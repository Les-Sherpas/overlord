#!/bin/bash
# Overlord.app's launcher, exec'd by its Mach-O main executable (crates/overlord-app) from Contents/Resources: open the
# overlordd that ~/.config/overlord/client.json names (`url`, written by `overlord client enroll`, the file the CLI
# reads). No file, or a loopback URL: install the LaunchAgents when the core job is missing, wait for
# `overlord daemon`, open the web app's sign-in on localhost, the host Google's loopback callback returns to (first
# telling the user to name their Google address in overlordd.json while it names none). Any other URL, a remote
# overlordd's: open it as is.
# OVERLORD_STATE_DIR, OVERLORD_API_PORT, OVERLORD_API_HOST, OVERLORD_LABEL_SUFFIX and OVERLORD_ROOT come from the
# environment, with the live defaults; Contents/Resources/install reads the same ones.
set -euo pipefail

root=${OVERLORD_ROOT:-$HOME/.local/share/overlord}
# From Finder this app gets only /usr/bin:/bin:/usr/sbin:/sbin: overlord's bin, then the user's login shell's PATH, as
# Contents/Resources/install builds it for the jobs.
login_path=${OVERLORD_LOGIN_PATH:-$("${SHELL:-/bin/zsh}" -lc 'printf "%s" "$PATH"' </dev/null 2>/dev/null || true)}
login_path=${login_path:-$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin}
export PATH="$root/bin:$login_path"

contents=$(cd "$(dirname "$0")/.." && pwd)
state=${OVERLORD_STATE_DIR:-$HOME/.local/state/overlord}
port=${OVERLORD_API_PORT:-7380}
# Where the daemon listens (crates/overlord/src/config/daemon.rs's API host), an IPv6 address in brackets.
host=${OVERLORD_API_HOST:-127.0.0.1}
case $host in *:*) host="[$host]" ;; esac
label=io.spare-cycles.overlord.core${OVERLORD_LABEL_SUFFIX:-}

# The web app's address and where to ask for the daemon's health: this Mac's defaults, or the client file's URL.
web=http://localhost:$port
health=http://$host:$port/healthz
client=$HOME/.config/overlord/client.json
url=
if [ -s "$client" ]; then
  url=$(plutil -extract url raw -o - "$client" 2>/dev/null || true)
fi
case $url in
  http://* | https://*) ;;
  *) url= ;;
esac
if [ -n "$url" ]; then
  url=${url%/}
  rest=${url#*://}
  authority=${rest%%/*}
  case $authority in
    127.0.0.1 | 127.0.0.1:* | localhost | localhost:* | "[::1]" | "[::1]":*) ;;
    *)
      # A remote overlordd: nothing of it runs here.
      open "$url"
      exit 0
      ;;
  esac
  # Loopback: the same port and path on localhost, the origin the sign-in and CORS accept.
  case $authority in
    *:*[0-9]) port_part=:${authority##*:} ;;
    *) port_part= ;;
  esac
  web=${url%%://*}://localhost$port_part${rest#"$authority"}
  health=$url/healthz
fi

alert() {
  osascript -e "display alert \"$1\" message \"$2\"" >/dev/null 2>&1 || true
  exit 1
}

if ! launchctl print "gui/$(id -u)/$label" >/dev/null 2>&1; then
  mkdir -p "$state/logs"
  if ! "$contents/Resources/install" >>"$state/logs/install.log" 2>&1; then
    alert "Overlord could not install" "The installer failed; its output: $state/logs/install.log"
  fi
fi

up=0
for _ in $(seq 60); do
  if curl -fsS -m 2 -o /dev/null "$health" 2>/dev/null; then
    up=1
    break
  fi
  sleep 1
done
[ "$up" = 1 ] || alert "Overlord did not start" "overlord daemon did not answer at ${health%/healthz} within 60 s; logs: $state/logs"

# Who may sign in (crates/overlord/src/api/web.rs's allowed_emails): overlordd.json's OVERLORD_AUTH_ALLOW. This
# shell's environment is not the daemon's (the LaunchAgent passes neither this nor OVERLORD_DAEMON_CONFIG), so the
# file is all the launcher can judge by. While it names no address, nobody can sign in: say where to add one, then
# open the sign-in.
config=$HOME/.config/overlord/overlordd.json
allow=
if [ -s "$config" ]; then
  allow=$(plutil -extract OVERLORD_AUTH_ALLOW raw -o - "$config" 2>/dev/null || true)
fi
if [ -z "${allow//[[:space:],]/}" ]; then
  osascript -e "display alert \"Nobody may sign in to Overlord yet\" message \"Add your Google address to $config as \\\"OVERLORD_AUTH_ALLOW\\\": \\\"you@example.com\\\" (several: comma-separated), then sign in with Google.\"" >/dev/null 2>&1 || true
fi
# Google sign-in needs this install's own OAuth client (crates/overlord/src/api/auth/google.rs): its id in the file. The
# secret may sit in the sealed store instead, which this shell cannot read, so only a missing id is said.
client=
if [ -s "$config" ]; then
  client=$(plutil -extract OVERLORD_GOOGLE_CLIENT_ID raw -o - "$config" 2>/dev/null || true)
fi
if [ -z "${client//[[:space:]]/}" ]; then
  osascript -e "display alert \"Google sign-in is off\" message \"Create a Google OAuth client of type Desktop app, then add its id and secret to $config as \\\"OVERLORD_GOOGLE_CLIENT_ID\\\" and \\\"OVERLORD_GOOGLE_CLIENT_SECRET\\\", then sign in with Google.\"" >/dev/null 2>&1 || true
fi
open "$web/login"
