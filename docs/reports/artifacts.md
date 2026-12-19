# Artifacts replace Keep in mind

Every document a session produces goes into one place: the Artifacts page (`/artifacts`, the rail entry that was
Notes). Keep in mind, its pins, the note kind and the `pin_*` verbs are gone.

## The Artifacts page

One row per artifact, newest first: title with its kind's icon, kind, ticket, project, session, published. Filter by
kind, ticket, project or session, search titles, group by kind or ticket. A row opens in the dock's Artifacts tab:
Markdown rendered, lavish HTML in its sandbox, image sets as pictures, an SVG diagram as an image. Links stay
`?artifact=art-…`.

| Light | Filtered by kind | Grouped by ticket |
|---|---|---|
| ![](artifacts/page-light.png) | ![](artifacts/page-filtered.png) | ![](artifacts/page-grouped.png) |

| Beside the open dock | Dark | Empty | Phone |
|---|---|---|---|
| ![](artifacts/page-beside-dock.png) | ![](artifacts/page-dark.png) | ![](artifacts/page-empty.png) | ![](artifacts/page-phone.png) |

## The reader in the dock

| Report | Report, dark | Image set | Diagram |
|---|---|---|---|
| ![](artifacts/reader-report.png) | ![](artifacts/reader-report-dark.png) | ![](artifacts/reader-images.png) | ![](artifacts/reader-diagram.png) |

## Kinds and how they arrive

| Kind | From |
|---|---|
| `report` | a merged pull request's `docs/{reports,research,plans}/*.md`, filed by overlordd with its PR |
| `doc` | `artifact_publish` of one `.md` |
| `lavish` | `artifact_publish` of one `.html` (live review, feedback in the chat) |
| `diagram` | `artifact_publish` of one `.svg` |
| `images` | `artifact_publish` of 1 to 20 pictures |

Every file but the lavish HTML is copied into overlordd's state, so it outlives the worktree.

## Where each pin went

| What a pin carried | Now |
|---|---|
| A document (doc pin) | an artifact (migration 134 moves the open ones) |
| An artifact's pin | nothing: the artifact is listed itself |
| A step only Loup can do, waiting on something | a `done` question (open notes migrate as such; the 13.7.0 and 13.9.0 upgrade notes are dropped) |
| An irreversible go | a `go` question |
| A decision taken and how to reverse it | the ticket's body or its `subject_note` |
| Merge auto-merge approval | a `go` question `merge-call-<slot>` in the main session's chat |
| MCP logins expired, unreadable prompt overrides, upgrade available or failed | host alerts on the panel |
| Merge slot uncalled | dropped |

## Verbs, plugins, settings

- New: `artifact_publish` (`files`, `title`), `artifact_end` (`id`), `artifact_list` (`slug`, `kind`). `overlord lavish`
  keeps only design, playbook, export and libraries.
- Gone: `pin_add`, `pin_list`, `pin_edit`, `pin_done`, `pin_undone`, the panel's `/pins/*` routes, the settings
  `pins.*-ttl-days`, `merge.callable-pin-seconds` and `panel.section.pins`, the memory's Keep in mind source.
- Plugin contract 1 stays compatible: `pins.list` answers an empty list and `pins.done`/`pins.undone` a 404, and the
  `pins.read`/`pins.write` permissions are still accepted. They go with contract major 2. Plugins read documents with
  `artifacts.list`; a report overlordd filed names `overlord` as its session there.
- Brief: rule `keep-in-mind` deleted; `role`, `quiet`, `merges`, `ask-tools`, the worker's `reply-lines` and the
  documentalist's `artifact` rule rewritten.
