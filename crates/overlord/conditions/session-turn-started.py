#!/usr/bin/env python3
import sys

session = ovl_arg("session")
body = ovl_get(f"sessions/{ovl_seg(session)}/turn")
if (body.get("turn_started_ts") or 0) > ovl_since():
    print(f"session {session} started a turn at {body['turn_started']}")
    sys.exit(0)
print(f"session {session} has not started a turn since the card was raised")
sys.exit(1)
