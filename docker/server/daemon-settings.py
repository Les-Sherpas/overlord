#!/usr/bin/env python3
# The server image's setup (docker/server/setup): merges settings into the daemon's own settings file
# (~/.config/overlord/overlordd.json), the way `overlord config set` writes it — every other key kept, the file's key
# order kept and the new keys appended, `JSON.stringify(value, null, 2)` and a trailing newline, mode 0600, the owner
# the daemon runs as. Prints "changed" when it wrote, nothing when the file already said this, so a task is idempotent.
#
# Usage: daemon-settings.py <file> KEY=VALUE... Each KEY is a daemon setting id (crates/overlord/src/config/daemon.rs,
# `DAEMON_ROWS`): `OVERLORD_BACKUP_TARGET`, `backup.workspace`, `OVERLORD_VIGIE_URL`, ... An empty VALUE leaves the
# key as the file has it, so a host that manages only some keys keeps the rest. Values are ids and addresses only: argv
# is visible to every local user, so a secret never comes through here.
import json
import os
import pwd
import sys

if len(sys.argv) < 2:
    sys.exit("usage: daemon-settings.py <file> KEY=VALUE...")
path = sys.argv[1]
wanted = {}
for pair in sys.argv[2:]:
    key, sep, value = pair.partition("=")
    if not sep or not key:
        sys.exit(f"not KEY=VALUE: {pair!r}")
    if value:
        wanted[key] = value

try:
    with open(path, encoding="utf-8") as handle:
        text = handle.read()
except FileNotFoundError:
    text = ""
held = json.loads(text) if text.strip() else {}
if not isinstance(held, dict) or any(not isinstance(value, str) for value in held.values()):
    sys.exit(f"{path} is not a JSON object of strings: {held!r}")

merged = {**held, **wanted}
if merged == held:
    sys.exit(0)

# The daemon owns this file; a file it has not made yet belongs to the user it runs as, and so does the directory.
try:
    stat = os.stat(path)
    owner = stat.st_uid, stat.st_gid
except FileNotFoundError:
    user = pwd.getpwnam("overlord")
    owner = user.pw_uid, user.pw_gid
    os.makedirs(os.path.dirname(path), exist_ok=True)
    os.chown(os.path.dirname(path), *owner)

tmp = f"{path}.{os.getpid()}.tmp"
with open(tmp, "w", encoding="utf-8") as handle:
    json.dump(merged, handle, indent=2, ensure_ascii=False)
    handle.write("\n")
os.chmod(tmp, 0o600)
os.chown(tmp, *owner)
os.replace(tmp, path)
print("changed")
