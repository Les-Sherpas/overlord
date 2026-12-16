#!/usr/bin/env bash
# The stack's proof (docs/specs/2026-12-15-server-compose-stack.md), on a throwaway Linux host with Docker and sudo
# (`pr / isolation`): builds the server image around the given overlord binary, runs the stack's own compose.yml (setup,
# then overlordd: the real daemon, its real spawner), and checks from outside and inside the container that
#   - the container is what compose.yml says and no more: not privileged, read-only root, cap_add SETUID SETGID KILL,
#     no CPU, memory, swap or pids limit, the host's network;
#   - overlordd holds no capability, its spawner exactly the three, both under umask 0007;
#   - a session user reads none of the files overlordd made in its state dir, nor lists it; the spawner runs commands as
#     a pool user (uid, no capability, no new privileges), signals and reaps them, and refuses overlordd's own user;
#   - nothing in the state dir is readable by others;
#   - the mimic, caddy and chrome roles reach their command as their user and primary group, in their 0700/0750
#     directory, with every capability but the service's dropped (a stand-in binary for proxyd, caddy and overlord).
# Usage: ci-isolation.sh <overlord binary>. Leaves the host's /var/lib/overlord* as it made them (a throwaway host).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
bin=$(realpath "${1:?usage: ci-isolation.sh <overlord binary>}")
project=$(mktemp -d)
fail=0
ok() { printf 'ok   %s\n' "$1"; }
bad() { printf 'FAIL %s\n' "$1"; fail=1; }

# --- the pins and the account ids, in seconds, before a build that would take minutes to fail on them
"$here/check-pins"

# --- the image, around this build's binary (the release's comes from its deb); no private releases (vendor/ empty)
install -d "$here/dist/bin" "$here/dist/web/dist"
install -m 0755 "$bin" "$here/dist/bin/overlord"
# écluse is not part of this boundary: the image only needs its binary present (a stand-in).
install -m 0755 "$bin" "$here/dist/bin/ecluse"
echo '<!doctype html><title>ci</title>' >"$here/dist/web/dist/index.html"
printf '{"version":"0.0.0-ci","tag":null,"commit":null}\n' >"$here/dist/version.json"
docker build --progress=plain --target server -t overlord-server:ci "$here" 2>&1 | tail -40
ok "built the server image"
# The ecluse target builds from the same context (the release pushes it): it runs as its own user, holding nothing.
docker build --progress=plain --target ecluse -t overlord-ecluse:ci "$here" 2>&1 | tail -20
[ "$(docker run --rm --entrypoint id overlord-ecluse:ci -u)" = 2600 ] && ok "the ecluse image runs as uid 2600" \
  || bad "the ecluse image does not run as uid 2600"

# --- the host, as the host play leaves it
for d in /var/lib/overlord /var/lib/overlord-sessions /var/lib/overlord-slots /var/lib/overlord-code /var/lib/overlord-tmp \
  /var/lib/mimic /var/lib/overlord-chrome /run/overlord-chrome /var/lib/caddy /etc/overlord; do
  sudo install -d -m 0755 "$d"
done
sudo chown 1000:1000 /var/lib/overlord
sudo tee /etc/overlord/overlord.env >/dev/null <<'EOF'
OVERLORD_INSTALL_DIR=/opt/overlord
OVERLORD_ROOT=/var/lib/overlord/.local/share/overlord
OVERLORD_STATE_DIR=/var/lib/overlord/.local/state/overlord
OVERLORD_API_HOST=127.0.0.1
OVERLORD_API_PORT=7380
OVERLORD_WEB_ORIGINS=http://localhost:7380
OVERLORD_MIMIC_URL=http://127.0.0.1:8080
HOME=/var/lib/overlord
PATH=/usr/local/node/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin
EOF
cp "$here/compose.yml" "$project/compose.yml"
printf 'OVERLORD_SESSION_POOL_SIZE=2\n' >"$project/host.env"
printf 'OVERLORD_SERVER_IMAGE=overlord-server:ci\nOVERLORD_CHROME_IMAGE=\n' >"$project/images.env"
compose() { docker compose --project-directory "$project" -f "$project/compose.yml" --env-file "$project/host.env" --env-file "$project/images.env" "$@"; }
S=/var/lib/overlord/.local/state/overlord

# --- setup, then overlordd alone (the CI image has no Mimic hub)
compose up setup >"$project/setup.log" 2>&1 || { cat "$project/setup.log"; bad "setup failed"; exit 1; }
ok "setup ran ($(grep -c 'setup:' "$project/setup.log") changes)"
out=$(compose run --rm --no-deps setup 2>&1 | grep 'setup:' || true)
[ -z "$out" ] && ok "setup a second time changes nothing" || bad "setup a second time changed: $out"
compose up -d --no-deps overlord
for _ in $(seq 60); do curl -fs -o /dev/null http://127.0.0.1:7380/healthz && break; sleep 1; done
curl -fsS -o /dev/null http://127.0.0.1:7380/healthz && ok "overlordd answers on the host's loopback (host network)" \
  || { compose logs overlord | tail -50; bad "overlordd never answered"; exit 1; }
c=$(compose ps -q overlord)

# --- the container itself
inspect() { docker inspect --format "$1" "$c"; }
[ "$(inspect '{{.HostConfig.Privileged}}')" = false ] && ok "not privileged" || bad "privileged"
[ "$(inspect '{{.HostConfig.ReadonlyRootfs}}')" = true ] && ok "read-only root filesystem" || bad "writable root filesystem"
[ "$(inspect '{{.HostConfig.NetworkMode}}')" = host ] && ok "host network" || bad "network $(inspect '{{.HostConfig.NetworkMode}}')"
caps=$(inspect '{{range .HostConfig.CapAdd}}{{println .}}{{end}}' | sed -n 's/^\(CAP_\)\{0,1\}\([A-Z_]\{1,\}\)$/\2/p' | sort | tr '\n' ' ')
[ "$caps" = "KILL SETGID SETUID " ] && ok "cap_add is SETUID SETGID KILL" || bad "cap_add: $caps"
[ "$(inspect '{{.HostConfig.CapDrop}}')" = "[ALL]" ] && ok "cap_drop ALL" || bad "cap_drop: $(inspect '{{.HostConfig.CapDrop}}')"
limits=$(docker inspect "$c" | python3 -c '
import json, sys
h = json.load(sys.stdin)[0]["HostConfig"]
set_ = {k: h.get(k) for k in ("NanoCpus", "CpuQuota", "CpuShares", "CpuPeriod", "Memory", "MemorySwap", "MemoryReservation",
    "PidsLimit", "BlkioWeight", "BlkioWeightDevice", "BlkioDeviceReadBps", "BlkioDeviceWriteBps", "BlkioDeviceReadIOps",
    "BlkioDeviceWriteIOps") if h.get(k)}
print(" ".join(f"{k}={v}" for k, v in sorted(set_.items())))')
[ -z "$limits" ] && ok "no CPU, memory, swap, pids or IO limit" || bad "limits: $limits"
[ "$(inspect '{{range .HostConfig.Ulimits}}{{if eq .Name "nofile"}}{{.Soft}}{{end}}{{end}}')" = 1048576 ] && ok "nofile 1048576" || bad "nofile"
inspect '{{range .HostConfig.SecurityOpt}}{{println .}}{{end}}' | grep -qx 'no-new-privileges:true' && ok "no-new-privileges" || bad "no no-new-privileges"
[ "$(inspect '{{.HostConfig.IpcMode}}')" = host ] && ok "the host's /dev/shm (ipc host)" || bad "ipc $(inspect '{{.HostConfig.IpcMode}}')"

# --- overlordd and its spawner, from the host's /proc
status_of() { sudo cat "/proc/$1/status"; }
field() { awk -v f="$1:" '$1 == f {print $2}'; }
daemon=$(pgrep -f '^/opt/overlord/bin/overlord daemon' | head -1)
spawner=$(pgrep -f '^/opt/overlord/bin/overlord __spawner' | head -1 || true)
[ -n "$daemon" ] || { bad "no overlordd process"; exit 1; }
st=$(status_of "$daemon")
[ "$(field Uid <<<"$st")" = 1000 ] && ok "overlordd runs as uid 1000" || bad "overlordd uid $(field Uid <<<"$st")"
for set in CapPrm CapEff CapAmb; do
  [ "$(field $set <<<"$st")" = 0000000000000000 ] && ok "overlordd $set empty" || bad "overlordd $set $(field $set <<<"$st")"
done
[ "$(field Umask <<<"$st")" = 0007 ] && ok "overlordd umask 0007" || bad "overlordd umask $(field Umask <<<"$st")"
if [ -n "$spawner" ]; then
  st=$(status_of "$spawner")
  [ "$(field CapAmb <<<"$st")" = 00000000000000e0 ] && ok "the spawner holds SETUID SETGID KILL ambient, nothing else" \
    || bad "the spawner's CapAmb $(field CapAmb <<<"$st")"
  [ "$(field NoNewPrivs <<<"$st")" = 1 ] && ok "the spawner has no new privileges" || bad "the spawner NoNewPrivs"
else
  bad "no spawner process: overlordd started no isolation"
fi

# --- a session user against overlordd's files
as() { docker exec -u "$1" "$c" "${@:2}"; }
made=$(as overlord find "$S" -maxdepth 1 -type f -printf '%f\n' | sort | tr '\n' ' ')
[ -n "$made" ] && ok "overlordd made its state files: $made" || bad "the state dir holds no file"
for f in $made; do
  err=$(as overlord-s01 cat "$S/$f" 2>&1 >/dev/null || true)
  case $err in *"Permission denied"*) ok "s01 cannot read $f (EACCES)" ;; *) bad "s01 reads $f: ${err:-no error}" ;; esac
done
err=$(as overlord-s01 ls "$S" 2>&1 >/dev/null || true)
case $err in *"Permission denied"*) ok "s01 cannot list the state dir" ;; *) bad "s01 lists the state dir: ${err:-no error}" ;; esac
err=$(as overlord-main cat "$S/api-token" 2>&1 >/dev/null || true)
case $err in *"Permission denied"*) ok "main cannot read api-token (EACCES)" ;; *) bad "main reads api-token: ${err:-no error}" ;; esac

# --- a main session on a host that started empty: setup made the shared agent dir and omp's key before overlordd ran
agent=/var/lib/overlord/.local/share/overlord/agent
key=/var/lib/overlord/.local/share/overlord/omp/credential.key
mode=$(docker exec "$c" stat -c '%U:%G %a' "$agent")
[ "$mode" = "overlord:overlord-main 2770" ] && ok "the agent dir is overlord:overlord-main 2770" || bad "the agent dir is $mode"
mode=$(docker exec "$c" stat -c '%U:%G %a' "$key")
[ "$mode" = "overlord:overlord-main 640" ] && ok "credential.key is overlord:overlord-main 640" || bad "credential.key is $mode"
[ "$(as overlord-main sh -c "base64 -d '$key' | wc -c")" = 32 ] && ok "main reads a 32-byte credential key" \
  || bad "main reads no 32-byte key from credential.key"
as overlord-main sqlite3 "$agent/probe.db" 'create table t(x); insert into t values (1);' \
  && ok "main opens a database in the agent dir" || bad "main cannot open a database in the agent dir"
as overlord-main rm -f "$agent/probe.db"

# --- the personal plugin workspace (decisions D25): the agents' group, setgid; overlordd seeds it, a main session writes it
ws=$S/plugins/personal
mode=$(as overlord stat -c '%U:%G %a' "$ws")
[ "$mode" = "overlord:overlord-agents 2770" ] && ok "the personal plugin workspace is overlord:overlord-agents 2770" \
  || bad "the personal plugin workspace is $mode"
for _ in $(seq 30); do as overlord test -f "$ws/AGENTS.md" && break; sleep 1; done
group=$(as overlord stat -c '%G' "$ws/AGENTS.md" 2>&1 || true)
[ "$group" = overlord-agents ] && ok "overlordd's seed keeps the workspace's group" || bad "the seeded AGENTS.md: $group"
as overlord-main sh -c "echo probe >'$ws/probe'" && [ "$(as overlord stat -c '%G' "$ws/probe")" = overlord-agents ] \
  && ok "main writes in the personal plugin workspace, its file in the agents' group" \
  || bad "main cannot write in the personal plugin workspace, or its file lost the group"
as overlord-main rm -f "$ws/probe"
open=$(as overlord find "$S" -xdev \( -type f -o -type d \) -perm /o+r -print | grep -v -x "$S" || true)
[ -z "$open" ] && ok "nothing under the state dir is readable by others" || bad "readable by others: $open"

# --- the real spawner, through its socket, as overlordd's user
sudo install -m 0644 "$here/../../scripts/ci/spawner_client.py" /var/lib/overlord-tmp/spawner_client.py
client() { docker exec -i -u overlord "$c" python3 /tmp/spawner_client.py "$S/spawner.sock" "$@"; }
[ "$(client spawn overlord-s01 / -- id -un </dev/null)" = overlord-s01 ] && ok "the spawner runs a command as overlord-s01" \
  || bad "the spawner did not run as overlord-s01"
st=$(client spawn overlord-s01 / -- cat /proc/self/status </dev/null)
for set in CapInh CapPrm CapEff CapAmb; do
  [ "$(field $set <<<"$st")" = 0000000000000000 ] && ok "a session's $set is empty" || bad "a session's $set $(field $set <<<"$st")"
done
err=$(client spawn overlord-s01 / -- cat "$S/api-token" </dev/null 2>&1 >/dev/null || true)
case $err in *"Permission denied"*) ok "a spawned session cannot read api-token (EACCES)" ;; *) bad "a spawned session reads api-token: ${err:-no error}" ;; esac
client refused overlord </dev/null >/dev/null && ok "the spawner refuses overlordd's own user" || bad "the spawner ran as overlordd's user"
client signal-sleeper overlord-s02 </dev/null && ok "a session's child is signalled through the spawner" || bad "signals"
client reap overlord-s02 </dev/null && ok "a reap kills every process of the pool user (the container's /proc)" || bad "reap"

# --- the other roles, through the real entrypoint and their service's capabilities, into the directories setup made
# theirs alone: root there holds no DAC_OVERRIDE, so only their own user can enter them.
probe=$project/probe
printf '#!/bin/sh\necho "probe $(id -un):$(id -gn) $(pwd)"\n' >"$probe"
chmod 0755 "$probe"
sudo install -d -m 0755 /etc/caddy
sudo touch /etc/caddy/aws-credentials
for d in mimic:750 caddy:700 overlord-chrome:700; do
  mode=$(stat -c %a "/var/lib/${d%%:*}")
  [ "$mode" = "${d#*:}" ] && ok "/var/lib/${d%%:*} is ${d#*:}" || bad "/var/lib/${d%%:*} is $mode, setup makes it ${d#*:}"
done
# role_reaches <user:group> <dir> <command...>: the role's command ran as that user and primary group, in that directory.
role_reaches() {
  local who=$1 dir=$2 out
  shift 2
  out=$("$@" 2>&1 || true)
  case $out in
    *"probe $who $dir"*) ok "the ${who%%:*} role runs its command as $who in $dir" ;;
    *) bad "the ${who%%:*} role did not reach its command as $who in $dir: $out" ;;
  esac
}
role_reaches mimic:mimic /var/lib/mimic compose run --rm --no-deps -T -v "$probe:/usr/bin/proxyd:ro" mimic
role_reaches caddy:caddy /var/lib/caddy compose --profile edge run --rm --no-deps -T -e OVERLORD_FQDN=ci.invalid \
  -v "$probe:/usr/local/bin/caddy:ro" caddy
# The chrome service's image is the server's plus Chrome, which CI does not build: the same entrypoint, its options.
role_reaches overlord-chrome:overlord-cdp /var/lib/overlord-chrome docker run --rm --read-only --cap-drop ALL \
  --cap-add SETUID --cap-add SETGID --security-opt no-new-privileges:true \
  -v /var/lib/overlord-chrome:/var/lib/overlord-chrome -v "$probe:/opt/overlord/bin/overlord:ro" overlord-server:ci chrome

# --- what overlordd or an older install left as its own (a workspace's .omp/, the mesh token omp made 0600) is shared
# by setup: a pool user reads the token and writes in a workspace dir overlordd made
ws_old=$S/workspaces/ci-old
run=/var/lib/overlord/.local/share/overlord/omp/root/run
as overlord sh -c "umask 077 && mkdir -p '$ws_old/.omp' '$run/daemon' && echo 'a: 1' >'$ws_old/.omp/config.yml' \
  && echo citoken >'$run/daemon/token' && chmod 0711 '$run'"
compose run --rm --no-deps setup >/dev/null 2>&1 || bad "setup failed over an older install's files"
as overlord-s01 cat "$run/daemon/token" >/dev/null 2>&1 && ok "a pool user reads the agent mesh's token" \
  || bad "a pool user cannot read the agent mesh's token: $(as overlord stat -c '%U:%G %a' "$run/daemon/token")"
as overlord-s02 cat "$ws_old/.omp/config.yml" >/dev/null 2>&1 && as overlord-s02 sh -c "echo x >'$ws_old/.omp/probe'" \
  && ok "a pool user reads and writes what overlordd left in a workspace dir" \
  || bad "a pool user cannot reach what overlordd left in a workspace dir"
as overlord-s02 rm -f "$ws_old/.omp/probe"

# --- isolation off (OVERLORD_SESSION_POOL_SIZE=0), the lever a host flips back: overlordd runs git itself, since
# `overlord __code-git` refuses to run without isolation
environ_of() { sudo cat "/proc/$1/environ" | tr '\0' '\n'; }
# Isolation on is what overlordd's environment says: the pool named (host.env's pool size, here 2) and the main user.
env_on=$(environ_of "$daemon")
grep -qx 'OVERLORD_SESSION_USERS=overlord-s01,overlord-s02' <<<"$env_on" \
  && ok "isolation on: the pool is overlord-s01,overlord-s02 (OVERLORD_SESSION_USERS)" \
  || bad "isolation on: OVERLORD_SESSION_USERS is '$(grep '^OVERLORD_SESSION_USERS=' <<<"$env_on")'"
grep -qx 'OVERLORD_SESSION_MAIN_USER=overlord-main' <<<"$env_on" \
  && ok "isolation on: main sessions run as overlord-main" || bad "isolation on: no OVERLORD_SESSION_MAIN_USER"
grep -qx 'OVERLORD_CODE_GIT=/opt/overlord/bin/overlord' < <(environ_of "$daemon") \
  && ok "isolation on: overlordd's git runs as the code user (OVERLORD_CODE_GIT)" || bad "isolation on: no OVERLORD_CODE_GIT"
OVERLORD_SESSION_POOL_SIZE=0 compose up -d --no-deps overlord
for _ in $(seq 60); do curl -fs -o /dev/null http://127.0.0.1:7380/healthz && break; sleep 1; done
off=$(pgrep -f '^/opt/overlord/bin/overlord daemon' | head -1 || true)
if [ -z "$off" ] || [ "$off" = "$daemon" ]; then
  compose logs overlord | tail -30
  bad "overlordd did not restart with isolation off"
else
  env_off=$(environ_of "$off")
  grep -q '^OVERLORD_CODE_GIT=' <<<"$env_off" && bad "isolation off, yet OVERLORD_CODE_GIT is set: every git fails" \
    || ok "isolation off: overlordd runs git itself (no OVERLORD_CODE_GIT)"
  grep -q '^OVERLORD_SESSION_USERS=' <<<"$env_off" && bad "isolation off, yet OVERLORD_SESSION_USERS is set" \
    || ok "isolation off: no session pool"
  pgrep -f '^/opt/overlord/bin/overlord __spawner' >/dev/null && bad "isolation off, yet a spawner runs" \
    || ok "isolation off: no spawner"
fi

compose down --timeout 20 >/dev/null 2>&1 || true
exit "$fail"
