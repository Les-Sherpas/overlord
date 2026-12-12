# Icon rail: no counts, one gap from the top

One token, `--rail-gap` (4px), now spaces every pair of neighbours in the rail. Measured in a browser (Storybook, `getBoundingClientRect`) on the head, the items and the group label.

| Gap | Before | After |
| --- | --- | --- |
| Head bottom → first item (home), open and folded | 0px | 4px |
| Item → item, same group | 4px | 4px |
| Home → "Workspace" label (open) | 4px | 4px |
| "Workspace" label → Tasks (open; label band is 24px) | 4px | 4px |
| Last page → Settings (the same group's next item) | 4px | 4px |
| Tasks → child row (a session's chat under Tasks, open) | 4px | 4px |
| Last item → rail's foot / the sheet footer | 0px | 4px (`py-rail` on the scroller) |
| Item height | 32px | 32px (40px on a coarse pointer, all gaps unchanged) |

Folded, the label is 0px high and out of the flow, so every folded gap is the same 4px (head → home, home → Tasks, … Settings). No count badge is drawn on any icon; the home's state dot stays. Counts are in the tooltip (`Tasks · 3 running · 2 sessions need attention`, `Lead · 2 asks · Idle`) and in the item's accessible name.

Screenshots: `before-*` and `after-*`, open and folded, light and dark, at 768 and 1440 (`rail-no-counts-top-gap/`).

Not checked: a real touch device or `pointer: coarse` emulation (its 40px height and the 4px gaps come from the same tokens), Safari and Firefox.
