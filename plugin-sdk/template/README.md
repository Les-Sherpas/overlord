# My plugin

A minimal Overlord plugin: one tab, `web/index.html` drawn by `web/main.js`. No build step.

## Start

1. Overlord's own plugins live in Les-Sherpas/overlord-plugins: copy this folder to `<name>/` at that repository's root
   and follow its README (it pins the Overlord release whose SDK it uses). Elsewhere, copy it anywhere outside
   Overlord. Rename `name` in `plugin.json` and this folder's `package.json`.
2. Add the folder to Settings → `plugins.dev_dirs`. Its tab appears.
3. Edit `web/main.js` or `web/index.html` and save: the tab reloads.
4. Check the manifest with `overlord plugin check .`.

## Test

    bun install
    bun test
    bun run check

`main.test.js` drives `start` with `fakeHost` from `@overlord/plugin-sdk/testing`, which needs no DOM. The SDK is not
published: outside this repository, point the `file:../` dependency at `plugin-sdk/` of the Overlord release you build
against. In Les-Sherpas/overlord-plugins the SDK is a types-only tsconfig path that its pull requests' CI does not
fetch: there, import its types only and keep the test's fake beside the plugin (its `journal/test/fakeHost.ts`).

## Publish

Add the folder to Les-Sherpas/overlord-plugins' `.omp-plugin/marketplace.json` as `./<name>`, or to another omp
marketplace with a `git-subdir` or `github` source pinned by `ref`. Users install it from the marketplace.
