#!/usr/bin/env python3
# The server image's setup (docker/server/setup): pairs the Overlord daemon with the Vigie of the same host, keys only on disk.
#   - Overlord's <state>/vigie-token is the bearer token whose SHA-256 Vigie keeps in its state/service-token.sha256.
#     When Overlord has no token, or one whose hash Vigie does not hold (a migrated Vigie, a fresh `vigie init`), a new
#     token (32 random bytes, base64url, as `vigie init` makes it) replaces both: vigied reads the hash at start only.
#   - Overlord's <state>/vigie-webhook-key is a copy of Vigie's state/webhook-key (both sign the events, both ways).
# Prints one line per file pair it rewrote (`token`, `webhook-key`), nothing when both already agree; never a value.
#
# Usage: vigie-pair.py <vigie state dir> <overlord state dir> (both owned by the user the two daemons run as).
import hashlib
import os
import secrets
import sys


def read(path):
    try:
        with open(path, encoding="utf-8") as handle:
            return handle.read().strip()
    except FileNotFoundError:
        return ""


def write_private(path, text, owner):
    tmp = f"{path}.{os.getpid()}.tmp"
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as handle:
        handle.write(text)
    os.chown(tmp, *owner)
    os.replace(tmp, path)


if len(sys.argv) != 3:
    sys.exit("usage: vigie-pair.py <vigie state dir> <overlord state dir>")
vigie_state, overlord_state = sys.argv[1], sys.argv[2]
stat = os.stat(overlord_state)
owner = stat.st_uid, stat.st_gid

hash_file = os.path.join(vigie_state, "service-token.sha256")
token_file = os.path.join(overlord_state, "vigie-token")
token = read(token_file)
if not token or hashlib.sha256(token.encode()).hexdigest() != read(hash_file).lower():
    token = secrets.token_urlsafe(32)
    write_private(hash_file, hashlib.sha256(token.encode()).hexdigest(), owner)
    write_private(token_file, token, owner)
    print("token")

key = read(os.path.join(vigie_state, "webhook-key"))
if not key:
    sys.exit(f"{vigie_state}/webhook-key is missing or empty: Vigie's state is incomplete (vigie init, or a full copy)")
key_file = os.path.join(overlord_state, "vigie-webhook-key")
if read(key_file) != key:
    write_private(key_file, key, owner)
    print("webhook-key")
