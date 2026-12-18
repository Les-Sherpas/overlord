#!/usr/bin/env python3
import sys

ticket = ovl_arg("ticket")
body = ovl_get(f"ticket-states/{ovl_seg(ticket)}")
if not body["open"]:
    print(f"ticket {ticket} closed at {body['closed']}")
    sys.exit(0)
print(f"ticket {ticket} is still open")
sys.exit(1)
