#!/usr/bin/env python3
import sys

repo, tag = ovl_arg("repo"), ovl_arg("tag")
body = ovl_get("tags", repo=repo, tag=tag)
if body["exists"]:
    print(f"{repo} has tag {tag} ({body.get('sha') or 'unknown sha'})")
    sys.exit(0)
print(f"{repo} has no tag {tag} yet")
sys.exit(1)
