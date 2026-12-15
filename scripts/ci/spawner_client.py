#!/usr/bin/env python3
"""A second implementation of the spawner's wire protocol (crates/overlord/src/isolation/wire.rs), for
scripts/ci/linux-isolation.sh: one request per connection, a big-endian u32 length then JSON, the child's three stdio
descriptors riding with the first byte (SCM_RIGHTS); newline-delimited JSON replies.

  spawner_client.py SOCKET spawn USER CWD -- ARGV...   run on this stdin, print its stdout/stderr, exit with its code
  spawner_client.py SOCKET refused USER                exit 0 when the spawner refuses to run anything as USER
  spawner_client.py SOCKET signal-sleeper USER         start `sleep 300` as USER, SIGTERM it, exit 0 if it died of it
  spawner_client.py SOCKET reap USER                   start a detached `sleep 300` as USER, reap USER, exit 0 if gone
"""

import json
import os
import signal
import socket
import struct
import sys
import time


def frame(request):
    body = json.dumps(request).encode()
    return struct.pack(">I", len(body)) + body


def connect(path):
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.connect(path)
    return sock


def replies(sock):
    buf = b""
    while True:
        chunk = sock.recv(65536)
        if not chunk:
            return
        buf += chunk
        while b"\n" in buf:
            line, buf = buf.split(b"\n", 1)
            yield json.loads(line)


def spawn(path, user, cwd, argv, env, stdio):
    sock = connect(path)
    request = {"op": "spawn", "user": user, "argv": argv, "env": env, "cwd": cwd, "group": True}
    socket.send_fds(sock, [frame(request)], stdio)
    return sock, replies(sock)


def child_env(user):
    keep = {k: v for k, v in os.environ.items() if k.startswith("ISO_") or k in ("PATH", "LANG")}
    keep["USER"] = user
    return keep


def run(path, user, cwd, argv):
    out_r, out_w = os.pipe()
    err_r, err_w = os.pipe()
    stdin = os.dup(0)
    sock, it = spawn(path, user, cwd, argv, child_env(user), [stdin, out_w, err_w])
    for fd in (stdin, out_w, err_w):
        os.close(fd)
    first = next(it)
    if "refused" in first:
        print(f"refused: {first['refused']['error']}", file=sys.stderr)
        return 125
    out = os.fdopen(out_r, "rb").read()
    err = os.fdopen(err_r, "rb").read()
    sys.stdout.buffer.write(out)
    sys.stderr.buffer.write(err)
    status = next(it)["exited"]["status"]
    if os.WIFEXITED(status):
        return os.WEXITSTATUS(status)
    return 128 + os.WTERMSIG(status)


def ask(path, request):
    sock = connect(path)
    socket.send_fds(sock, [frame(request)], [])
    return next(replies(sock))


def main():
    path, verb = sys.argv[1], sys.argv[2]
    if verb == "spawn":
        user, cwd, dashes = sys.argv[3], sys.argv[4], sys.argv[5]
        assert dashes == "--"
        sys.exit(run(path, user, cwd, sys.argv[6:]))
    null = os.open("/dev/null", os.O_RDWR)
    if verb == "refused":
        user = sys.argv[3]
        sock, it = spawn(path, user, "/", ["true"], {}, [null, null, null])
        first = next(it)
        print(first)
        sys.exit(0 if "refused" in first else 1)
    if verb == "signal-sleeper":
        user = sys.argv[3]
        sock, it = spawn(path, user, "/", ["sleep", "300"], {"PATH": "/usr/bin:/bin"}, [null, null, null])
        pid = next(it)["started"]["pid"]
        assert ask(path, {"op": "signal", "pid": pid, "signal": signal.SIGTERM, "group": True}) == {"done": {"ok": True}}
        # A pid the spawner did not start is never signalled.
        assert ask(path, {"op": "signal", "pid": os.getpid(), "signal": 0, "group": False}) == {"done": {"ok": False}}
        status = next(it)["exited"]["status"]
        sys.exit(0 if os.WIFSIGNALED(status) and os.WTERMSIG(status) == signal.SIGTERM else 1)
    if verb == "reap":
        user = sys.argv[3]
        argv = ["/bin/sh", "-c", "setsid sleep 300 </dev/null >/dev/null 2>&1 & echo $!"]
        out_r, out_w = os.pipe()
        sock, it = spawn(path, user, "/", argv, {"PATH": "/usr/bin:/bin"}, [null, out_w, null])
        os.close(out_w)
        next(it)
        pid = int(os.fdopen(out_r).read().strip())
        next(it)
        assert os.path.exists(f"/proc/{pid}"), "the detached sleeper runs"
        assert ask(path, {"op": "reap", "user": user}) == {"done": {"ok": True}}
        for _ in range(50):
            try:
                with open(f"/proc/{pid}/stat") as stat:
                    if stat.read().split()[2] == "Z":
                        sys.exit(0)
            except (FileNotFoundError, ProcessLookupError):
                sys.exit(0)  # the sleeper is gone between two reads: reaped, which is what this verb asserts
            time.sleep(0.1)
        sys.exit(1)
    sys.exit(f"unknown verb {verb}")


if __name__ == "__main__":
    main()
