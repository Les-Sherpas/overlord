import { fileURLToPath } from "node:url";
import type { UserConfig } from "@hey-api/openapi-ts";

/**
 * The client is generated from the committed contract, never hand-written: `openapi.json` is what overlordd serves,
 * and `packages/api/src/client/` is git-ignored so it cannot drift from it. `zod` with `definitions: true` gives every
 * `components.schemas` entry its own schema (the event stream parses `AgentEvent` with it), and the sdk validates
 * every response against them.
 *
 * The import is type-only on purpose: the generator runs from `tools/openapi-gen/`, which pins TypeScript 6 for
 * itself (Overseer ADR 0002), and loading `defineConfig` from here would pull in `web/`'s TypeScript 7 instead.
 *
 * The paths are resolved from this file, not the shell's directory, because `gen` runs the generator from
 * `tools/openapi-gen/`.
 */
const config: UserConfig = {
  input: fileURLToPath(new URL("../../openapi.json", import.meta.url)),
  output: fileURLToPath(new URL("./src/client", import.meta.url)),
  plugins: [
    "@hey-api/client-fetch",
    { name: "zod", definitions: true },
    { name: "@hey-api/sdk", validator: "zod" },
    {
      name: "@tanstack/react-query",
      // A `text/event-stream` GET is no query: the generated queryOptions for it do not typecheck, and the chat
      // page reads the stream with an EventSource.
      $hooks: {
        operations: {
          isQuery: (operation) =>
            operation.responses?.["200"]?.mediaType === "text/event-stream" ? false : undefined,
        },
      },
    },
  ],
};

export default config;
