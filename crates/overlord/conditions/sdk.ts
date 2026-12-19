// Overlord condition SDK (TypeScript on Bun), prepended to every bun condition script. It reaches overlordd through its
// public API only, GET, with the read-scoped token in OVERLORD_TOKEN. `await ovlGet("ticket-states/my-slug")` returns the
// decoded JSON body; a 404 (the named thing does not exist) ends the script with 3, any other failure with 2, both
// saying why. `ovlArg("pr")` reads the card's argument `pr` (COND_PR); `ovlSince()` is when the card was raised.
function ovlArg(param: string): string {
  const value = process.env[`COND_${param.toUpperCase().replaceAll("-", "_")}`] ?? "";
  if (value === "") {
    console.error(`${param} is required`);
    process.exit(2);
  }
  return value;
}

function ovlSince(): number {
  return Number(process.env.OVERLORD_SINCE ?? "0");
}

function ovlSeg(text: string): string {
  return encodeURIComponent(text);
}

async function ovlGet(path: string, query: Record<string, string> = {}): Promise<any> {
  const params = new URLSearchParams({ project: process.env.OVERLORD_KEY ?? "", ...query });
  const url = `${process.env.OVERLORD_URL}/api/${path}?${params}`;
  let answer: Response;
  try {
    answer = await fetch(url, {
      headers: { authorization: `Bearer ${process.env.OVERLORD_TOKEN}` },
      signal: AbortSignal.timeout(30_000),
    });
  } catch (e) {
    console.error(`cannot reach overlordd at ${process.env.OVERLORD_URL}: ${e}`);
    process.exit(2);
  }
  const body = await answer.text();
  if (answer.status === 404) {
    let why = `not found: ${path}`;
    try {
      why = JSON.parse(body).error ?? why;
    } catch {}
    console.error(why);
    process.exit(3);
  }
  if (!answer.ok) {
    console.error(`overlordd answered ${answer.status} for ${path}: ${body.slice(0, 300)}`);
    process.exit(2);
  }
  return JSON.parse(body);
}

type OvlFetchInit = {
  method?: string;
  headers?: Record<string, string>;
  body?: string;
  /** `{ref: "secret:perso/NAME", header: "Authorization", prefix: "Bearer "}` or `{ref, query: "appid"}`. */
  secret?: { ref: string; header?: string; query?: string; prefix?: string };
};

/**
 * A lens's refresh script calls an external HTTPS API through overlordd's egress proxy; overlordd adds the secret's
 * value once the user allowed this lens to send it to that host. Resolves to `{status, headers, body}` (the body as
 * text); a refusal (no consent yet, a revoked host) ends the script with 2, saying why.
 */
async function ovlFetch(
  url: string,
  init: OvlFetchInit = {},
): Promise<{ status: number; headers: Record<string, string>; body: string }> {
  const lens = process.env.OVERLORD_LENS ?? "";
  if (lens === "") {
    console.error("ovlFetch runs in a lens's refresh script only");
    process.exit(2);
  }
  const params = new URLSearchParams({ project: process.env.OVERLORD_KEY ?? "" });
  let answer: Response;
  try {
    answer = await fetch(`${process.env.OVERLORD_URL}/api/lenses/${encodeURIComponent(lens)}/fetch?${params}`, {
      body: JSON.stringify({ url, ...init }),
      headers: {
        authorization: `Bearer ${process.env.OVERLORD_TOKEN}`,
        "content-type": "application/json",
      },
      method: "POST",
      signal: AbortSignal.timeout(45_000),
    });
  } catch (e) {
    console.error(`cannot reach overlordd at ${process.env.OVERLORD_URL}: ${e}`);
    process.exit(2);
  }
  const text = await answer.text();
  if (!answer.ok) {
    let why = text.slice(0, 300);
    try {
      why = JSON.parse(text).error ?? why;
    } catch {}
    console.error(`fetch ${url}: ${why}`);
    process.exit(2);
  }
  return JSON.parse(text);
}
