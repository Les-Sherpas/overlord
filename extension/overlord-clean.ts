// overlord-clean: a credential value the vault handed out never stays in a tool result. While overlordd's cleaner is
// active (a value was handed out since it started), every tool result of the session passes through `POST
// /api/vault/clean` before it is saved in the session file, sent to the provider or relayed to Mimic: each text block
// comes back with every form of every handed-out value replaced by `[secret]`, and `content` is patched with the answer.
//
// Cleaning is inactive until the first value is handed out, which is the common case: the extension then costs one
// cheap `GET /api/vault/clean` at most every `ACTIVE_TTL_MS`. Once the answer is active it stays so (the cleaner is active until
// overlordd restarts, and the next POST would say as much). It fails closed: while overlordd cannot say whether the
// cleaner is active, or cannot clean a result (unreachable, an error status, an answer this file cannot read), every
// text block of the result is replaced by a placeholder that says it was withheld, with one warning per outage. Only
// an answer of `active: false` lets results pass untouched.
//
// Active in a session overlord started (`OVERLORD_URL` and `OVERLORD_TOKEN` from its environment); registers
// `/overlord-clean`, which overlordd's supervisor reads from `get_available_commands` to log whether it loaded.
import process from "node:process";
import type { ExtensionAPI, ExtensionContext, ToolResultEvent } from "@oh-my-pi/pi-coding-agent";
import { endpointOf, identity } from "./lib/overlord.ts";

/** How long an answer of "not active" holds before overlordd is asked again. */
const ACTIVE_TTL_MS = 5000;
/** How long one call to overlordd's cleaner may take. */
const CLEAN_TIMEOUT_MS = 10_000;

type Block = ToolResultEvent["content"][number];

/** The `texts` of a `{ "texts": [...] }` answer, or null for any other shape. */
function textsOf(value: unknown): string[] | null {
  const texts =
    typeof value === "object" && value !== null ? Reflect.get(value, "texts") : undefined;
  return Array.isArray(texts) && texts.every((t) => typeof t === "string")
    ? (texts as string[])
    : null;
}

/** What replaces a text block overlordd could not clean. */
function withheld(why: string): Block {
  return {
    text: `[overlord-clean: overlordd could not clean this result (${why}); it was withheld. Retry once overlordd answers.]`,
    type: "text",
  };
}

/** `fetcher`'s JSON answer from the cleaner, or a thrown reason. */
async function ask(
  fetcher: typeof fetch,
  base: string,
  token: string,
  method: "GET" | "POST",
  body?: unknown,
): Promise<unknown> {
  const res = await fetcher(`${base}/api/vault/clean`, {
    body: body === undefined ? undefined : JSON.stringify(body),
    headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
    method,
    signal: AbortSignal.timeout(CLEAN_TIMEOUT_MS),
  });
  if (!res.ok) {
    throw new Error(`overlordd answered ${res.status}`);
  }
  return res.json();
}

/** `fetcher` and `now` are the network and the clock: tests hand in their own. */
export default function (
  pi: ExtensionAPI,
  fetcher: typeof fetch = fetch,
  now: () => number = Date.now,
): void {
  const endpoint = identity(process.env) === null ? null : endpointOf(process.env);
  if (endpoint === null) {
    return;
  }
  const base = endpoint.url.replace(/\/+$/u, "");
  let state: "inactive" | "unknown" | "active" = "inactive";
  let reason = "";
  let checkedAt = Number.NEGATIVE_INFINITY;
  let checking: Promise<void> | null = null;
  let warned = false;

  pi.registerCommand("overlord-clean", {
    description: "Show whether tool results are being cleaned of handed-out credential values",
    handler: async (_args, ctx) => {
      ctx.ui.notify(`overlord-clean: ${state} (${base})`, "info");
    },
  });
  const warn = (ctx: ExtensionContext, e: unknown) => {
    if (!warned) {
      warned = true;
      const why = e instanceof Error ? e.message : String(e);
      ctx.ui.notify(
        `overlord-clean: overlordd cannot clean tool results (${why}); results are withheld`,
        "warning",
      );
    }
  };

  /** Whether cleaning is active, inactive, or unknown: the answer held for `ACTIVE_TTL_MS` unless active, which holds for good. */
  const stateOf = async (ctx: ExtensionContext): Promise<typeof state> => {
    if (state !== "active" && now() - checkedAt >= ACTIVE_TTL_MS) {
      checking ??= (async () => {
        try {
          const answer = await ask(fetcher, base, endpoint.token, "GET");
          const on =
            typeof answer === "object" && answer !== null && Reflect.get(answer, "active") === true;
          state = on ? "active" : "inactive";
          warned = false;
        } catch (e) {
          state = "unknown";
          reason = e instanceof Error ? e.message : String(e);
          warn(ctx, e);
        }
        checkedAt = now();
        checking = null;
      })();
    }
    await checking;
    return state;
  };

  pi.on("tool_result", async (event: ToolResultEvent, ctx: ExtensionContext) => {
    const known = await stateOf(ctx);
    if (known === "inactive") {
      return undefined;
    }
    const at = event.content.flatMap((b, i) => (b.type === "text" ? [i] : []));
    if (at.length === 0) {
      return undefined;
    }
    const withhold = (why: string) => {
      const content: Block[] = [...event.content];
      for (const i of at) {
        content[i] = withheld(why);
      }
      return { content };
    };
    if (known === "unknown") {
      return withhold(reason);
    }
    try {
      const sent = at.map((i) => (event.content[i] as { text: string }).text);
      const cleaned = textsOf(await ask(fetcher, base, endpoint.token, "POST", { texts: sent }));
      if (cleaned === null || cleaned.length !== sent.length) {
        throw new Error("overlordd answered texts this extension cannot read");
      }
      warned = false;
      if (cleaned.every((t, n) => t === sent[n])) {
        return undefined;
      }
      const content: Block[] = [...event.content];
      at.forEach((i, n) => {
        content[i] = { text: cleaned[n] as string, type: "text" };
      });
      return { content };
    } catch (e) {
      warn(ctx, e);
      return withhold(e instanceof Error ? e.message : String(e));
    }
  });
}
