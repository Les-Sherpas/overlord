# Plugin system spec: dock screens as sandboxed omp plugins

The full spec is [docs/design/plugin-system/README.md](../design/plugin-system/README.md). The implementation tickets
are in [plan.md](../design/plugin-system/plan.md), and the 24 decisions, with how to reverse each, are in
[decisions.md](../design/plugin-system/decisions.md). Status: proposed, waiting for your approval. Nothing is built.

- **An Overlord plugin is an omp plugin.** It uses the Agent Plugins 1.0.0 format, and Overlord's part is one block in
  `plugin.json#extensions["com.les-sherpas.overlord"]`, which omp ignores by design. omp installs, lists, upgrades,
  removes, enables and distributes plugins through marketplaces, which are git repositories. omp has no web UI surface
  and no permission model, and those are the only two layers Overlord adds.
- **A screen is a sandboxed iframe.** It has an opaque origin and no network by default, and it is served from the
  plugin's `web/` folder behind a capability URL. This is the model lavish artifacts already use. It talks to the host
  only through a `postMessage` bridge whose JSON Schema is generated from Rust. It gets the colour theme as tokens, and
  it never sees a cookie, a token or the app.
- **Data comes from a new, versioned `/api/plugin/v1` surface.** Every operation carries a permission. The web host
  checks the grant, and the server checks it again for audit and rate limits. The permissions are: workspace reads,
  transcript, pin writes, GitHub reads (queries only), declared files, and declared origins for loading and for links.
  Each one is shown in plain words before you enable a plugin, and a change of permissions asks again.
- **Plugins have no backend in v1.** None of the five PRs needs one once the host offers GitHub reads, declared file
  reads, per-plugin storage and settings. Chantiers' ranking and progress run in the frame.
- **The five dock PRs as plugins:**
  - Journal and Messages need no server code.
  - Chantiers and Actions need only `github.graphql`.
  - Decisions needs one generic core field, "artifact waiting on you".
  - The Rust code they add (about 3,300 lines) would stay out of the core.
- **Contract versioning:** a breaking change to the contract is contract major 2, and only ships in an Overlord major
  release.
- **First ticket (small):** the manifest, the loader reading omp's plugin list, screen registration in the dock, and
  one reference plugin. The plugin tickets follow, in this order: Journal, Decisions, Chantiers,
  Messages and Actions.
