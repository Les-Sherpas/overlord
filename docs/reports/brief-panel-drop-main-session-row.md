# Brief panel: the main session's row removed

The dock's Brief tab no longer draws the second row (main session's name, "· main session", "Open chat"). The tab opens on the asks band, then Keep in mind.

## Before and after

_Screenshots for this report stay in the repository's private archive._

Phone (the dock is folded behind its button, so the tab itself is unchanged there).

## What changed

- `web/src/features/brief/Brief.tsx`: `BriefTab` renders the body directly; the `DockRow`, the `Open chat` link, the route read (`useRouterState`, `chatSessionOf`) and the unused imports are gone. With no main session, the explanation is the tab's only content.
- `web/src/features/brief/Pinned.tsx`: the `main` prop is dropped; the empty state reads "Nothing to keep in mind: notes and documents pinned for you appear here."
- `Brief.test.tsx` pins that the tab draws no dock row and no "Open chat" link on the Tasks page, and the new empty-state wording.

## Look-alikes left in place

- `ArtifactPanel` "Open chat": opens the chat of the session that published that artifact, in a tab about that artifact. Not the main session, and not beside Keep in mind.
- `TicketPanel` and `FilePanel` `DockRow`s: facts and actions about their own ticket or file.
- Sessions table and Needs-you rows "Open chat": per-session chat links on rows for other sessions.

## Reaching the main chat without the row

The sidebar's main-session entry (`MainHome`) and the phone's bottom-bar chat tab both link to `/`. The row was never the only way in.
