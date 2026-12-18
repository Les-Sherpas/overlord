#!/usr/bin/env python3
import sys

pr = ovl_arg("pr")
body = ovl_get("pulls", url=pr)
checks, head = body["checks"], body["head"][:12]
if checks == "passed":
    print(f"checks passed on {head} of {pr}")
    sys.exit(0)
if checks == "failed":
    print(f"checks failed on {head} of {pr}: {', '.join(body['failed'])}")
    sys.exit(4)
if checks in ("pending", "none"):
    print(f"checks are {checks} on {head} of {pr}")
    sys.exit(1)
print(f"{pr} has unknown checks: {checks}", file=sys.stderr)
sys.exit(2)
