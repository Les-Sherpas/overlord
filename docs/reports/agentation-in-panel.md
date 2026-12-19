# Agentation in the panel

Settings → Panel → **Show Agentation annotations** (`panel.section.agentation`, experimental, off by default) mounts
[Agentation](https://github.com/benjitaylor/agentation)'s toolbar once at the panel's root. Every annotation goes to the
agentation-mcp server omp runs beside the sessions, and the workspace's main session is told.

- **Panel elements:** Agentation's own toolbar, talking to `/agentation/{workspace}/…`, overlordd's authenticated
  same-origin proxy to `OVERLORD_AGENTATION_URL` (default `http://127.0.0.1:4747`). The panel CSP's `connect-src 'self'`
  covers it.
- **Mockups (lenses, lavish artifacts):** their frames are opaque-origin sandboxes with no network, so Agentation cannot
  reach into them. Each lens and artifact gets an **Annotate** button instead: click an element of the mockup, write the
  comment in Agentation's own popup, and the panel posts it through the same proxy with the page `overlord://lens/<id>` or
  `overlord://artifact/<id>`.
- **The main session:** one `[agentation]` notice per 5 s batch, counting the annotations and naming
  `mcp__agentation_get_all_pending`; it never quotes a comment. No polling.

Verified end to end on a scratch overlordd: both test annotations below came back from `mcp__agentation_get_all_pending`
with their exact comment and page (`http://localhost:18977/settings`, `overlord://lens/e2e-mockup`).

## The toolbar on

![Agentation's toolbar, bottom right, with the flag on](agentation-in-panel/toolbar-on.png)

## An annotation on a panel element

![Commenting the "Workspace name" label](agentation-in-panel/panel-annotation-comment.png)

![The annotation's marker on the label](agentation-in-panel/panel-annotation-added.png)

## An annotation on a lens

![Annotate on the "E2E mockup" lens: Agentation's popup on its Subscribe button](agentation-in-panel/lens-annotation.png)
