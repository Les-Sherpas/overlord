#!/usr/bin/env python3
import sys

pr = ovl_arg("pr")
body = ovl_get("pulls", url=pr)
state = body["state"]
if state == "merged":
    print(f"{pr} is merged ({body.get('merge_commit') or 'no merge commit'})")
    sys.exit(0)
if state == "open":
    print(f"{pr} is still open")
    sys.exit(1)
if state == "closed":
    print(f"{pr} was closed without merging")
    sys.exit(4)
print(f"{pr} has an unknown state: {state}", file=sys.stderr)
sys.exit(2)
