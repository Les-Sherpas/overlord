#!/usr/bin/env python3
import sys

scope, name = ovl_arg("scope"), ovl_arg("name")
if ovl_get(f"credentials/{ovl_seg(scope)}/{ovl_seg(name)}")["exists"]:
    print(f"credential {scope}/{name} holds a value")
    sys.exit(0)
print(f"credential {scope}/{name} has no value yet")
sys.exit(1)
