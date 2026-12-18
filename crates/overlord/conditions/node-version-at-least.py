#!/usr/bin/env python3
import re
import sys


def parts(version):
    return [int(n) for n in re.findall(r"\d+", version)]


node, wanted = ovl_arg("node"), ovl_arg("version")
body = ovl_get(f"nodes/{ovl_seg(node)}")
if not (body["enrolled"] and body["online"]):
    print(f"node {node} is not online")
    sys.exit(1)
have = body.get("version")
if not have:
    print(f"node {node} has not named its version")
    sys.exit(1)
print(f"node {node} runs {have} (wanted at least {wanted})")
sys.exit(0 if parts(have) >= parts(wanted) else 1)
