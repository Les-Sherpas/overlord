# web: `@overlord/api` and `@overlord/core` (shared packages)

Goal: separate concerns in `web/` so a React Native app can later reuse the data and logic layers. Web behaviour and look do not change. No mobile dependency is added (no react-native, Expo, NativeWind).

## Layers

```
web/src (views: JSX, Tailwind, router, DOM)  ->  @overlord/core  ->  @overlord/api
                                             ->  @overlord/api
```

| Layer | Path | Holds | Never |
|---|---|---|---|
| `@overlord/api` | `packages/api/src` | generated hey-api client (`src/client`, git-ignored, `bun run gen`), zod schemas, query/mutation hooks and keys, event-stream transport and cache sync, `ApiPlatform` (the adapter) | DOM, window/document/storage/EventSource, router, `web/` |
| `@overlord/core` | `packages/core/src` | reducers, selectors, formatting, sorting/filtering, event-stream folds, design tokens as data, headless hooks (state + actions returning view-model data, no JSX) | DOM, react-dom, router, Tailwind class names, `web/` |
| `web/src` | views | components (JSX), Tailwind, routes, the web `ApiPlatform` (`web/src/platform.ts`), browser-only helpers (storage, toast, motion, key handling) | logic a second client would need |

`packages/*` typecheck with no DOM lib (`packages/tsconfig.base.json`: `lib` ES2023 + WebWorker, `types: []`) and lint with `noRestrictedImports` / `noRestrictedGlobals` (`packages/biome.jsonc`). `bun run check` (root) and `web`'s `bun run lint` / `typecheck` fail on a violation.

## Conventions

- Destination of `web/src/features/<f>/<name>.ts` is `packages/{api|core}/src/<f>/<name>.ts`, imported as `@overlord/{api|core}/<f>/<name>` (package.json `exports` map `./*` to `src/*.ts`; no barrel files). Web-wide modules from `web/src/lib` sit at the package root (`@overlord/core/time`).
- Anything that talks to overlordd (sdk calls, query keys, `queryOptions`, mutations, invalidation, streams) is `@overlord/api`. Anything that decides, folds or formats is `@overlord/core`. core may import api; api imports nothing of core.
- The platform is injected, never imported: `configureApi(platform, queryClient)` (`@overlord/api/client`) takes base URL, credentials mode, CSRF cookie reader, event-stream transport, foreground visibility, passkey ceremonies. Streams open through `openEventStream` (`@overlord/api/stream`). Timers: `setTimeout`/`setInterval` globals, typed `ReturnType<typeof setTimeout>`, never `window.*`.
- Headless hook: React state/effects/callbacks, returns plain data and handlers. A view calls it and renders. React and `@tanstack/react-query` are allowed in packages; `react-dom` is not.
- Tests: unit only. A moved module keeps its test next to it (`*.test.ts` in the package; Node env). A hook test that needs a DOM carries `// @vitest-environment jsdom`. Test helpers a package test needs live in `packages/*/src/testing/` (`@overlord/api/testing/fakeOverlordd`, `fixtures/snapshot.json`, `todos`, `followups`, `platform`).
- Clean cutover: move, never copy; no re-export shims; update every importer; delete the original.
- Views keep their DOM/Tailwind; a view that mixed logic and markup keeps only the markup.

## Verification (this host: `node` is unusable, run through bun)

From `web/`:
- typecheck: `bun --bun node_modules/.bin/tsc -b ../packages/api/tsconfig.client.json && bun --bun node_modules/.bin/tsc --noEmit -p ../packages/api && bun --bun node_modules/.bin/tsc --noEmit -p ../packages/core && bun --bun node_modules/.bin/tsc --noEmit -p tsconfig.json`
- unit tests: `bun --bun node_modules/.bin/vitest run --pool=threads --project unit --project packages [files]`
- lint/format: the native biome binary `web/node_modules/.bun/@biomejs+cli-linux-arm64@2.6.8/node_modules/@biomejs/cli-linux-arm64/biome` (`ci --error-on-warnings .` in `web/` and in `packages/`; `check --write` to fix).
- client generation: `cd packages/api/tools/openapi-gen && bun --bun node_modules/.bin/openapi-ts -f ../../openapi-ts.config.ts`.
