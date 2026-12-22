#!/usr/bin/env python3
# The server image's setup (docker/server/setup): what a fresh `vigie init` leaves for the host to give, taken from the Overlord
# beside it. Run as the user both daemons run as after `vigie init`.
#   - Missing config/mcp.json: the five servers Vigie reads (google-workspace, google-perso, whatsapp, imessage, slack) from
#     Overlord's agent mcp.json, by the rules of `vigie import` (Les-Sherpas/vigie, crates/vigie-import/src/files.rs,
#     `mcp_json`): a header that runs Overlord's `mcp-auth token` is dropped, `oauth.clientId` is dropped but for Slack
#     (Vigie registers its own client for the others), `oauth.callbackPort` is dropped. `!cmd` headers (`sops -d …`) are
#     kept: they run as the same user, with the same ~/.config/sops/age/keys.txt.
#   - Without an explicit identity, an unset age recipient or the marked fresh-init default is initialized from the
#     shared keys.txt (made when absent). An explicit identity keeps its configured or Vigie-default recipient.
# Prints one line per file it wrote, nothing else; never a value.
#
# Usage: vigie-seed.py <vigie config dir> <overlord agent mcp.json> <age keys.txt>
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

SERVERS = ["google-workspace", "google-perso", "whatsapp", "imessage", "slack"]
FIXED_CLIENT_SERVERS = ["slack"]
# vigie init's vigie_core::config::DEFAULT_RECIPIENT in the shipped Vigie.
INIT_RECIPIENT = "age1a83ee8atea5gq7mu7mjvjazwnyuy26aejtcfm37ffayepkzjkamstur93z"


def write_private(path: str, text: str) -> None:
    tmp = f"{path}.{os.getpid()}.tmp"
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            handle.write(text)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp, path)
    finally:
        if os.path.exists(tmp):
            os.unlink(tmp)


def _key_recipients(keys: Path) -> list[str]:
    result = subprocess.run(
        ["age-keygen", "-y", keys], check=True, capture_output=True, text=True
    )
    recipients = result.stdout.split()
    if not recipients:
        sys.exit("vigie-seed.py: age-keygen returned no recipients")
    return recipients


def _sync_directory(path: Path) -> None:
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def _shared_recipients(keys: Path) -> list[str]:
    if keys.exists():
        recipients = _key_recipients(keys)
    else:
        directory = keys.parent
        missing = []
        while not directory.exists():
            missing.append(directory)
            directory = directory.parent
        keys.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        for directory in reversed(missing):
            _sync_directory(directory.parent)
        with tempfile.TemporaryDirectory(prefix=".age-keygen-", dir=keys.parent) as stage:
            staged = Path(stage) / "keys.txt"
            subprocess.run(["age-keygen", "-o", staged], check=True, capture_output=True)
            recipients = _key_recipients(staged)
            with staged.open("rb") as handle:
                os.fsync(handle.fileno())
            # Publish the validated key atomically, without clobbering another creator's identity.
            try:
                os.link(staged, keys)
            except FileExistsError:
                recipients = _key_recipients(keys)
            else:
                print("keys.txt")
    # Also flush on a retry after publication but before the directory entry was made durable.
    _sync_directory(keys.parent)
    return recipients


def vigie_mcp(host):
    servers = next((s for s in (host.get("mcpServers"), host.get("servers")) if isinstance(s, dict) and s), {})
    out = {}
    for name in SERVERS:
        entry = servers.get(name)
        if not isinstance(entry, dict):
            continue
        entry = json.loads(json.dumps(entry))
        headers = entry.get("headers")
        if isinstance(headers, dict):
            for header in [h for h, v in headers.items() if isinstance(v, str) and v.startswith("!") and " mcp-auth token " in v]:
                del headers[header]
            if not headers:
                del entry["headers"]
        oauth = entry.get("oauth")
        if isinstance(oauth, dict):
            if name not in FIXED_CLIENT_SERVERS:
                oauth.pop("clientId", None)
            oauth.pop("callbackPort", None)
        out[name] = entry
    return {"mcpServers": out}


if len(sys.argv) != 4:
    sys.exit("usage: vigie-seed.py <vigie config dir> <overlord agent mcp.json> <age keys.txt>")
config, host_mcp, keys = sys.argv[1:]

vigie_json = os.path.join(config, "vigie.json")
pending_age = os.path.join(config, ".overlord-age-seed.pending")
fresh = os.path.exists(pending_age)
with open(vigie_json, encoding="utf-8") as handle:
    settings = json.load(handle)
age = settings.setdefault("age", {})
recipient = age.get("recipient")
# Respect the effective recipient of an explicit identity even if it is omitted.
if age.get("identity") is None and (not recipient or (fresh and recipient == INIT_RECIPIENT)):
    recipients = _shared_recipients(Path(keys))
    if recipient not in recipients:
        age["recipient"] = recipients[0]
        write_private(vigie_json, json.dumps(settings, indent=2, ensure_ascii=False) + "\n")
        print("vigie.json: age.recipient")
if fresh:
    # Don't clear the marker until the new vigie.json directory entry is durable.
    fd = os.open(config, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
        os.unlink(pending_age)
        os.fsync(fd)
    finally:
        os.close(fd)

mcp = os.path.join(config, "mcp.json")
if not os.path.exists(mcp) and os.path.exists(host_mcp):
    with open(host_mcp, encoding="utf-8") as handle:
        seeded = vigie_mcp(json.load(handle))
    write_private(mcp, json.dumps(seeded, indent=2, ensure_ascii=False) + "\n")
    print(f"mcp.json: {', '.join(seeded['mcpServers']) or 'no server'}")
