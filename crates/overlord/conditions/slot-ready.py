#!/usr/bin/env python3
import sys

slot = ovl_arg("slot")
state = ovl_get(f"merge/slots/{ovl_seg(slot)}")["state"]
print(f"merge slot {slot} is {state}")
if state in ("ready", "called", "landing", "merged"):
    sys.exit(0)
if state in ("cancelled", "expired"):
    sys.exit(4)
sys.exit(1)
