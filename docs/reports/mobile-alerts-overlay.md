# The main session's chat is never covered

Screenshots of the home before and after, at 390×844 and 360×740 on a phone and 1440×900 and 1024×768 at the desk (`docs/reports/mobile-alerts-overlay/before/`, `after/`), taken from the `Features/Shell/Home` stories (`OnAPhone*`, `AtTheDesk*`) in a headless browser.

DESIGN.md's rule one: nothing ever takes place over the main session chat or prevents the user from reading it or writing to it. What waits on the owner (questions, approvals, stalled or stopped sessions) is one 44px "Needs you" bar over the composer with a count, at every size. A tap opens it: a bottom sheet on a phone, a scrolling region under the bar at the desk. One tap closes it. An answered approval leaves the chat for the notifications centre. Nothing pops up over the main chat, a banner is one line, and the queue and the work lines scroll inside a share of the window. `web/scripts/chat-room.ts` (`just web-chat-room`, in `just web-gate`) measures it.
