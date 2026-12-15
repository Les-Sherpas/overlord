# Mobile: questions and alerts no longer swallow the chat

Screenshots of the phone home before and after, at 390×844 and 360×740 (`docs/reports/mobile-alerts-overlay/before/`, `after/`), taken from the `Features/Shell/Home` stories (`OnAPhone*`) in a real browser.

On a phone, what waits on the owner (questions, approvals, stalled sessions) is one 44px bar over the composer, "Needs you · 2 asks · Ann stalled · 2 approvals" with a count. Tapping it opens a bottom sheet, at most 80% of the screen, that scrolls. An approval that was answered leaves the chat and is posted to the notifications' centre.
