// overlord-clean: a credential value the vault handed out never stays in a tool result. While overlordd's cleaner is
// active (a value was handed out since it started), every tool result of the session passes through `POST
// /api/vault/clean` before it is saved in the session file, sent to the provider or relayed to Mimic: each text block
// comes back with every handed-out value's forms and Overlord session bearers replaced by `[secret]`, and `content`
// is patched with the answer. Session bearers are masked locally when inactive or when an older cleaner returns them.
//
// Until cleaning is confirmed active, each result with text gets its own `GET /api/vault/clean` status check: the
// vault may hand out its first value between results. A confirmed active state keeps sending text to the cleaner.
// If status is unreadable or a result cannot be cleaned, every text block is withheld, with one warning per outage.
//
// Active in a session overlord started (`OVERLORD_URL` and `OVERLORD_TOKEN` from its environment); registers
// `/overlord-clean`, which overlordd's supervisor reads from `get_available_commands` to log whether it loaded.
import process from "node:process";
import type { ExtensionAPI, ExtensionContext, ToolResultEvent } from "@oh-my-pi/pi-coding-agent";
import { endpointOf, identity } from "./lib/overlord.ts";

/** How long one call to overlordd's cleaner may take. */
const CLEAN_TIMEOUT_MS = 10_000;

type Block = ToolResultEvent["content"][number];

/** Issued session bearers encode 32 random bytes as 43 base64url characters without padding (`store/tokens.rs`). */
const SESSION_BEARER = /ovl_a_[A-Za-z0-9_-]{43}/gu;

/** Only an explicit boolean status can tell us whether cleaning is active. */
function activeOf(value: unknown): boolean {
  if (
    typeof value !== "object" ||
    value === null ||
    !("active" in value) ||
    typeof value.active !== "boolean"
  ) {
    throw new Error("overlordd answered a cleaner status this extension cannot read");
  }
  return value.active;
}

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

export default function (pi: ExtensionAPI, fetcher: typeof fetch = fetch): void {
  const endpoint = identity(process.env) === null ? null : endpointOf(process.env);
  if (endpoint === null) {
    return;
  }
  const base = endpoint.url.replace(/\/+$/u, "");
  let state: "inactive" | "unknown" | "active" = "unknown";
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

  pi.on("tool_result", async (event: ToolResultEvent, ctx: ExtensionContext) => {
    const textBlocks = event.content.flatMap((b, i) =>
      b.type === "text" ? [{ i, text: b.text }] : [],
    );
    if (textBlocks.length === 0) {
      return undefined;
    }
    const patch = (texts?: string[]) => {
      let content: Block[] | undefined;
      textBlocks.forEach(({ i, text }, n) => {
        const cleaned = (texts === undefined ? text : texts[n])?.replace(
          SESSION_BEARER,
          "[secret]",
        );
        if (cleaned !== undefined && cleaned !== text) {
          content ??= [...event.content];
          content[i] = { text: cleaned, type: "text" };
        }
      });
      return content === undefined ? undefined : { content };
    };
    try {
      const active =
        state === "active" || activeOf(await ask(fetcher, base, endpoint.token, "GET"));
      if (active) {
        state = "active";
      }
      // A late inactive answer must not replace a concurrent confirmation of activity.
      if (state !== "active") {
        state = "inactive";
        warned = false;
        return patch();
      }
      const texts = textBlocks.map(({ text }) => text);
      const cleaned = textsOf(await ask(fetcher, base, endpoint.token, "POST", { texts }));
      if (cleaned === null || cleaned.length !== texts.length) {
        throw new Error("overlordd answered texts this extension cannot read");
      }
      warned = false;
      return patch(cleaned);
    } catch (e) {
      if (state !== "active") {
        state = "unknown";
      }
      warn(ctx, e);
      const content = [...event.content];
      const replacement = withheld(e instanceof Error ? e.message : String(e));
      for (const { i } of textBlocks) {
        content[i] = replacement;
      }
      return { content };
    }
  });
}
