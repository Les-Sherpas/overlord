#!/usr/bin/env bash
# The session isolation proof (docs/specs/2026-12-15-session-isolation.md), on a throwaway Linux host with sudo: the
# real `overlord __spawner`, given CAP_SETUID CAP_SETGID CAP_KILL in its ambient set as overlord.service.d/
# 50-session-isolation.conf gives them, runs commands as pool users, and every read of overlordd's secrets and of
# another session's files fails with EACCES, while what a session needs (its area, git in the shared code tree,
# `gh alias list`) works. The runner's own user plays overlordd's. Usage: linux-isolation.sh <overlord binary>.
set -euo pipefail

# Installed where session users can reach them, as the package installs /opt/overlord/bin: the runner's home is not
# traversable by other users.
ci=/opt/ovl-ci
here="$(cd "$(dirname "$0")" && pwd)"
sudo install -d -m 0755 "$ci"
sudo install -m 0755 "$(realpath "$1")" "$ci/overlord"
sudo install -m 0644 "$here/spawner_client.py" "$here/fake_overlordd.py" "$ci/"
bin="$ci/overlord"
client="$ci/spawner_client.py"
me="$(id -un)"
my_uid="$(id -u)"
fail=0
ok() { printf 'ok   %s\n' "$1"; }
bad() { printf 'FAIL %s\n' "$1"; fail=1; }

# --- users: the pool, the main user, the code user; overlordd's user in each of their groups
sudo groupadd -f overlord-agents
for u in overlord-s01 overlord-s02 overlord-main overlord-code; do
  id "$u" >/dev/null 2>&1 || sudo useradd --system --user-group --create-home --home-dir "/var/lib/ovl-slots/$u" \
    --shell /usr/sbin/nologin -G overlord-agents "$u"
done
sudo usermod -aG overlord-agents,overlord-s01,overlord-s02,overlord-main,overlord-code "$me"
# This shell predates those groups: what must act with them runs through `as_me`.
as_me() { sudo setpriv --reuid="$me" --regid="$me" --init-groups -- "$@"; }

# --- overlordd's home, as overlord-ansible leaves it: traversable, every secret 0600 in 0700 or 0711 dirs
H=/var/lib/ovl-home
S=$H/.local/state/overlord
R=/var/lib/ovl-sessions
sudo rm -rf "$H" "$R"
sudo install -d -o "$me" -g "$me" -m 0711 "$H" "$R"
as_me bash -euc '
  H='"$H"' S='"$S"' R='"$R"'
  umask 077
  install -d -m 0711 "$H/.local" "$H/.local/state" "$S" "$H/.local/share" "$H/.local/share/overlord" "$H/.config"
  install -d -m 0700 "$H/.config/gh" "$H/.config/sops" "$H/.config/sops/age" "$H/.ssh" "$S/node-transcripts"
  for f in state.db api-token mimic-key woodpecker.token vigie-token session-host.json github-app.pem central-key node-transcripts/n.jsonl; do
    echo secret >"$S/$f"; chmod 0600 "$S/$f"
  done
  echo "github.com: {oauth_token: secret}" >"$H/.config/gh/hosts.yml"
  echo AGE-SECRET-KEY >"$H/.config/sops/age/keys.txt"
  echo key >"$H/.ssh/id_ed25519_work"
  # The shared agent dir, the main user'"'"'s: a main transcript, and the omp credential key.
  install -d -m 2770 -g overlord-main "$H/.local/share/overlord/agent" "$H/.local/share/overlord/agent/sessions"
  ( umask 007; echo main-line >"$H/.local/share/overlord/agent/sessions/main.jsonl" )
  # Two sessions'"'"' areas, as overlordd makes them: 2770, group the lease'"'"'s.
  for pair in A:overlord-s01 B:overlord-s02; do
    a=${pair%%:*} g=${pair#*:}
    install -d -m 2770 -g "$g" "$R/$a" "$R/$a/home" "$R/$a/tmp" "$R/$a/agent" "$R/$a/agent/sessions"
    ( umask 007; echo "$a-line" >"$R/$a/agent/sessions/$a.jsonl" )
  done
  # The code tree: group overlord-agents, setgid, group-writable; a repository, a worktree, a bare remote.
  install -d -m 2775 -g overlord-agents "$H/code"
  cd "$H/code"
  umask 002
  git init -q --bare --shared=group remote.git
  git init -q --shared=group work
  git -C work config user.email ci@example.invalid
  git -C work config user.name ci
  git -C work commit -q --allow-empty -m first
  git -C work remote add origin "$H/code/remote.git"
  git -C work push -q origin HEAD:main
  git -C work worktree add -q -b feat "$H/code/wt"
  chgrp -R overlord-agents "$H/code"
  find "$H/code" -type d -exec chmod g+ws {} +
  chmod -R g+rw "$H/code"
'

# --- the spawner, with the unit's three capabilities in its ambient set, overlordd's stdin held by a fifo
export OVERLORD_SESSION_USERS=overlord-s01,overlord-s02 OVERLORD_SESSION_MAIN_USER=overlord-main \
  OVERLORD_CODE_USER=overlord-code OVERLORD_SESSIONS_ROOT="$R" OVERLORD_STATE_DIR="$S" HOME="$H"
sock="$S/spawner.sock"
fifo="$(mktemp -u)"
mkfifo "$fifo"
ready="$(mktemp)"
sudo --preserve-env=OVERLORD_SESSION_USERS,OVERLORD_SESSION_MAIN_USER,OVERLORD_CODE_USER,OVERLORD_SESSIONS_ROOT,OVERLORD_STATE_DIR,HOME,PATH \
  setpriv --reuid="$me" --regid="$me" --init-groups \
  --inh-caps=+setuid,+setgid,+kill --ambient-caps=+setuid,+setgid,+kill \
  --bounding-set=-all,+setuid,+setgid,+kill --no-new-privs -- \
  "$bin" __spawner <"$fifo" >"$ready" &
exec 9>"$fifo"
for _ in $(seq 100); do grep -q ready "$ready" && break; sleep 0.1; done
grep -q ready "$ready" || { echo "the spawner never said ready"; exit 1; }
ok "the spawner started with its three capabilities"
cap_eff() { awk '/^CapEff/ {print $2}' "/proc/$1/status"; }
spawner_pid="$(pgrep -f "^$bin __spawner" | head -1)"
[ "$(cap_eff "$spawner_pid")" != 0000000000000000 ] && ok "the spawner holds capabilities" || bad "the spawner holds none"

as_user() { local u=$1 cwd=$2; shift 2; as_me python3 "$client" "$sock" spawn "$u" "$cwd" -- "$@"; }

# --- EACCES on every secret of overlordd's, and on another session's files
for f in "$S/state.db" "$S/api-token" "$S/mimic-key" "$S/github-app.pem" "$S/central-key" "$S/node-transcripts/n.jsonl" \
  "$H/.config/gh/hosts.yml" "$H/.config/sops/age/keys.txt" "$H/.ssh/id_ed25519_work" \
  "$R/B/agent/sessions/B.jsonl" "$H/.local/share/overlord/agent/sessions/main.jsonl"; do
  err="$(as_user overlord-s01 "$R/A/home" cat "$f" 2>&1 >/dev/null || true)"
  case $err in *"Permission denied"*) ok "s01 cannot read $f (EACCES)" ;; *) bad "s01 reads $f: ${err:-no error}" ;; esac
done
# A file overlordd makes in its state dir with no explicit mode, under the unit's UMask=0007, is out of reach too.
as_me bash -c "umask 0007; echo fresh >'$S/fresh-file'"
err="$(as_user overlord-s01 "$R/A/home" cat "$S/fresh-file" 2>&1 >/dev/null || true)"
case $err in *"Permission denied"*) ok "s01 cannot read a file overlordd just made under UMask=0007" ;; *) bad "s01 reads a fresh state file: ${err:-no error}" ;; esac
err="$(as_user overlord-s01 "$R/A/home" ls "$S" 2>&1 >/dev/null || true)"
case $err in *"Permission denied"*) ok "s01 cannot list the state dir" ;; *) bad "s01 lists the state dir: ${err:-no error}" ;; esac
for f in "$S/state.db" "$S/api-token" "$S/mimic-key" "$H/.config/gh/hosts.yml" "$R/A/agent/sessions/A.jsonl"; do
  err="$(as_user overlord-main "$R/A/home" cat "$f" 2>&1 >/dev/null || true)"
  case $err in *"Permission denied"*) ok "main cannot read $f (EACCES)" ;; *) bad "main reads $f: ${err:-no error}" ;; esac
done

# --- what a session needs works
[ "$(as_user overlord-s01 "$R/A/home" cat "$R/A/agent/sessions/A.jsonl")" = A-line ] && ok "s01 reads its own transcript" || bad "s01 cannot read its own transcript"
[ "$(as_user overlord-main / cat "$H/.local/share/overlord/agent/sessions/main.jsonl")" = main-line ] && ok "main reads the shared agent dir" || bad "main cannot read the shared agent dir"
as_me cat "$R/A/agent/sessions/A.jsonl" >/dev/null && ok "overlordd's user reads a session's transcript" || bad "overlordd's user cannot read a session's transcript"
status="$(as_user overlord-s01 / cat /proc/self/status)"
s01_uid="$(id -u overlord-s01)"
[ "$(awk '/^Uid:/ {print $2,$3,$4,$5}' <<<"$status")" = "$s01_uid $s01_uid $s01_uid $s01_uid" ] && ok "real, effective, saved and fs uid are s01's" || bad "uids: $(grep ^Uid <<<"$status")"
for set in CapInh CapPrm CapEff CapAmb; do
  [ "$(awk "/^$set/ {print \$2}" <<<"$status")" = 0000000000000000 ] && ok "$set empty" || bad "$set: $(grep "^$set" <<<"$status")"
done
[ "$(awk '/^NoNewPrivs/ {print $2}' <<<"$status")" = 1 ] && ok "no new privileges" || bad "NoNewPrivs not set"
as_user overlord-s01 / setpriv --reuid="$my_uid" true 2>/dev/null && bad "s01 became overlordd's user" || ok "s01 cannot switch to overlordd's user"
as_user overlord-s01 / python3 -c "import os; os.setresuid($my_uid, $my_uid, $my_uid)" 2>/dev/null && bad "s01 setresuid to overlordd's uid" || ok "s01 cannot setresuid back (saved uid is its own)"

# git in the shared code tree, as a session: the guard's probes, a commit and a push (C-GUARD)
gitenv=(env HOME="$R/A/home" GIT_CONFIG_NOSYSTEM=1)
as_me bash -c "printf '[safe]\n\tdirectory = *\n[user]\n\tname = s\n\temail = s@example.invalid\n' >'$R/A/home/.gitconfig'"
as_user overlord-s01 "$H/code/wt" "${gitenv[@]}" git rev-parse HEAD >/dev/null && ok "git rev-parse as s01" || bad "git rev-parse as s01"
as_user overlord-s01 "$H/code/wt" "${gitenv[@]}" git symbolic-ref HEAD >/dev/null && ok "git symbolic-ref as s01" || bad "git symbolic-ref as s01"
as_user overlord-s01 "$H/code/wt" "${gitenv[@]}" git config --get-regexp '^remote\.' >/dev/null && ok "git config --get-regexp as s01" || bad "git config as s01"
as_user overlord-s01 "$H/code/wt" "${gitenv[@]}" sh -c 'echo x >f && git add f && git commit -qm s01' && ok "git commit as s01" || bad "git commit as s01"
as_user overlord-s01 "$H/code/wt" "${gitenv[@]}" git push --dry-run origin feat && ok "git push --dry-run as s01" || bad "git push --dry-run as s01"
as_user overlord-s01 "$H/code/wt" "${gitenv[@]}" git push -q origin feat && ok "git push as s01" || bad "git push as s01"
if command -v gh >/dev/null; then
  as_user overlord-s01 "$H/code/wt" env HOME="$R/A/home" GH_CONFIG_DIR="$R/A/home/.config/gh" gh alias list >/dev/null 2>&1 \
    && ok "gh alias list as s01 (its own config dir)" || bad "gh alias list as s01"
fi

# --- the guard checker as a session user (C-GUARD): its git probes in the shared worktree, its own gh config dir, its
# remote calls to overlordd (a stand-in here) all work, so it decides instead of failing closed
port=17380
python3 "$ci/fake_overlordd.py" "$port" example/repo 2>"$(mktemp)" &
fake_pid=$!
# The guard judges a push by its push URL, and lets one to a local bare repository through: GitHub's, here.
as_user overlord-s01 "$H/code/wt" "${gitenv[@]}" git remote set-url origin https://github.com/example/repo.git
for _ in $(seq 50); do (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && break; sleep 0.1; done
guard_check() {
  printf '{"tool":"bash","cwd":"%s","input":{"command":"%s"}}' "$H/code/wt" "$1" |
    as_user overlord-s01 "$H/code/wt" env HOME="$R/A/home" OVERLORD_SESSION=Worker1 \
      OVERLORD_PROFILE=worker OVERLORD_KEY=/ci/isolation OVERLORD_URL="http://127.0.0.1:$port" OVERLORD_TOKEN=ci \
      OVERLORD_STATE_DIR="$S" "$bin" guard check 2>&1
}
# The verdict: "pass", "block: <rule>", or "none: <what came back>".
verdict() {
  python3 -c '
import json, re, sys
text = sys.stdin.read()
try:
    a = json.loads(text)
except ValueError:
    print("none: " + text[:300].replace("\n", " ")); sys.exit()
if "checker failed" in (a.get("notify") or ""):
    print("failed: " + a["notify"])
elif a.get("block"):
    m = re.search(r"rule `([^`]+)`", a.get("reason") or "")
    print("block: " + (m.group(1) if m else (a.get("reason") or "")[:200]))
else:
    print("pass")'
}
v="$(guard_check "git push origin feat" | verdict)"
[ "$v" = pass ] && ok "guard check as s01 lets a feature-branch push through" || bad "guard check as s01 on a feature push: $v"
v="$(guard_check "git push origin HEAD:main" | verdict)"
case $v in "block: "*) ok "guard check as s01 refuses a push to main ($v)" ;; *) bad "guard check as s01 on a push to main: $v" ;; esac
kill "$fake_pid" 2>/dev/null || true

# --- overlordd's own git runs as the code user: a hook a session plants never runs as overlordd's user
# The marker goes where the code user may write: it cannot reach a session's area.
marks="$(mktemp -d)"
chmod 1777 "$marks"
# diff.external: repository config git runs on any `git diff` with a change, as overlordd's footprint reads them.
as_user overlord-s01 "$H/code/wt" "${gitenv[@]}" sh -c "echo changed >>f && git config diff.external \"sh -c 'id -un >$marks/whoran' --\"" \
  || bad "planting diff.external"
code_git() {
  (cd "$H/code/wt" && as_me env OVERLORD_SESSION_USERS="$OVERLORD_SESSION_USERS" OVERLORD_CODE_USER=overlord-code \
    OVERLORD_STATE_DIR="$S" HOME="$H" PATH="$PATH" "$bin" __code-git "$@")
}
code_git diff >/dev/null || true
# The marker is the code user's (0660 under the spawner's umask): read as root, and its owner checked too.
ran="$(sudo cat "$marks/whoran" 2>/dev/null || true)"
owner="$(stat -c %U "$marks/whoran" 2>/dev/null || true)"
[ "$ran/$owner" = overlord-code/overlord-code ] && ok "a planted diff.external ran as overlord-code under overlordd's git" \
  || bad "the planted diff.external ran as '${ran:-nobody}' (marker owner '${owner:-none}')"
as_user overlord-s01 "$H/code/wt" "${gitenv[@]}" git config --unset diff.external || true

# --- the spawner's own refusals and its signals
as_me python3 "$client" "$sock" refused root >/dev/null && ok "the spawner refuses root" || bad "the spawner ran as root"
as_me python3 "$client" "$sock" refused "$me" >/dev/null && ok "the spawner refuses overlordd's own user" || bad "the spawner ran as overlordd's user"
as_me python3 "$client" "$sock" signal-sleeper overlord-s01 && ok "a child is signalled through the spawner, a stranger's pid is not" || bad "signals"
as_me python3 "$client" "$sock" reap overlord-s02 && ok "a reap kills every process of the pool user" || bad "reap"
# Only overlordd's user may talk to the spawner.
sudo -u overlord-s01 test -r "$client" || bad "s01 cannot read the test client itself"
err="$(sudo -u overlord-s01 python3 "$client" "$sock" refused overlord-s02 2>&1 || true)"
case $err in *PermissionError*"$sock"* | *"connect"*"Permission denied"*) ok "a session user cannot reach the spawner's socket" ;;
  *) bad "a session user reached the spawner, or failed elsewhere: $err" ;; esac

# --- overlordd closing its end stops the spawner and its children
exec 9>&-
for _ in $(seq 50); do kill -0 "$spawner_pid" 2>/dev/null || break; sleep 0.1; done
kill -0 "$spawner_pid" 2>/dev/null && bad "the spawner outlived overlordd" || ok "the spawner exits when overlordd's end closes"

exit "$fail"
