/**
 * What a plugin's grants allow (README sections 4 to 6): which permission each `/api/plugin/v1` operation, live topic and
 * action needs, which files `files.read` may read and which pages `openUrl` may open. The host (`PluginFrame`) and
 * `fakeHost` both refuse with these rules, so a plugin's unit test meets the refusals the real host sends. Pure: grants
 * arrive as arguments.
 */
import type {
  Permission,
  PluginBridgeError,
  PluginOperation,
  PluginTopic,
} from "./contract.gen.ts";

export type PermissionKind = Permission["kind"];

/** The permission each operation needs; null for the implicit ones (`workspace.read`, `storage`, `settings`, `net.fetch`). Checked against `openapi.json` by a test. */
export const OPERATION_PERMISSION: Readonly<Record<PluginOperation, PermissionKind | null>> = {
  "artifacts.list": "artifacts.read",
  "asks.list": "asks.read",
  "ecluse.queues": "ecluse.read",
  "files.read": "files.read",
  "github.graphql": "github.read",
  "net.fetch": null,
  "pins.done": "pins.write",
  "pins.list": "pins.read",
  "pins.undone": "pins.write",
  "sessions.list": "sessions.read",
  "sessions.transcript": "transcript.read",
  "settings.get": null,
  "storage.delete": null,
  "storage.get": null,
  "storage.list": null,
  "storage.set": null,
  "tickets.get": "tickets.read",
  "tickets.list": "tickets.read",
  "todos.list": "todos.read",
  "workspace.get": null,
};

/** The permissions that open each topic: any one of them does. Empty: the plugin's own storage and settings, open to all. */
export const TOPIC_PERMISSIONS: Readonly<Record<PluginTopic, readonly PermissionKind[]>> = {
  artifacts: ["artifacts.read"],
  plugin: [],
  "plugin-files": ["files.read"],
  "session-status": ["sessions.read"],
  sessions: ["sessions.read"],
  snapshot: ["tickets.read", "pins.read", "asks.read"],
  todos: ["todos.read"],
};

/** The refusal for `op` when `grants` lacks its permission; null when the call may go on. */
export function permissionDenied(
  grants: readonly Permission[],
  op: PluginOperation,
): PluginBridgeError | null {
  const needed = OPERATION_PERMISSION[op];
  if (needed === null || grants.some((grant) => grant.kind === needed)) {
    return null;
  }
  return {
    code: "permission_denied",
    message: `${op} needs the ${needed} permission, which was not allowed.`,
  };
}

/** `path`'s parts after its root (`/` or `~/`), and which root; null for any other path, or one with an empty, `.` or `..` part. */
function rooted(path: string): { readonly home: boolean; readonly parts: string[] } | null {
  const home = path.startsWith("~/");
  if (!(home || path.startsWith("/")) || /[\\\0]/u.test(path)) {
    return null;
  }
  const parts = path.slice(home ? 2 : 1).split("/");
  return parts.every((part) => part !== "" && part !== "." && part !== "..")
    ? { home, parts }
    : null;
}

/** Whether `name` fits `glob`, whose only wildcard is `*` (any run inside one part), as the server matches it. */
function globFits(glob: string, name: string): boolean {
  const escaped = glob.split("*").map((piece) => piece.replace(/[.+?^${}()|[\]\\]/gu, "\\$&"));
  return new RegExp(`^${escaped.join(".*")}$`, "u").test(name);
}

/**
 * The refusal for a `files.read` of `path` when no granted `files.read` path can cover it; null when one may. The host
 * does not know the home folder: a `~/` path and an absolute one (either way round) can be the same file only when the
 * absolute one is longer and ends with the `~/` one's parts, and the server, which knows the home folder, decides.
 */
export function fileDenied(grants: readonly Permission[], path: string): PluginBridgeError | null {
  const wanted = rooted(path);
  const declared = grants.flatMap((grant) => (grant.kind === "files.read" ? grant.paths : []));
  const covers = (pattern: string): boolean => {
    const glob = rooted(pattern);
    if (glob === null || wanted === null) {
      return false;
    }
    const sameRoot = glob.home === wanted.home;
    // The parts both spell the same way: all of them, or the `~/` side's against the end of the absolute side's.
    const tail = sameRoot || glob.home ? glob.parts.length : wanted.parts.length;
    const lengthFits = sameRoot
      ? glob.parts.length === wanted.parts.length
      : (glob.home ? wanted : glob).parts.length > tail;
    const wantedTail = wanted.parts.slice(-tail);
    return (
      lengthFits &&
      glob.parts.slice(-tail).every((part, at) => globFits(part, wantedTail[at] ?? ""))
    );
  };
  if (declared.some(covers)) {
    return null;
  }
  return {
    code: "permission_denied",
    message: `${path} is not a file this plugin declared in files.read.`,
  };
}

/**
 * The refusal for reading or following session `session`'s conversation when `grants` holds no `transcript.read`
 * covering it (any session, or the main one `main` only); null when it may go on.
 */
export function transcriptDenied(
  grants: readonly Permission[],
  session: string,
  main: string | null,
): PluginBridgeError | null {
  const covers = grants.some(
    (grant) =>
      grant.kind === "transcript.read" &&
      (grant.sessions === "any" || (main !== null && session === main)),
  );
  if (covers) {
    return null;
  }
  return {
    code: "permission_denied",
    message: `Reading ${session}'s conversation needs a transcript.read permission covering it, which was not allowed.`,
  };
}

/** The string param `key` of a call's params; null when there is none. */
function stringParam(params: unknown, key: string): string | null {
  if (typeof params !== "object" || params === null) {
    return null;
  }
  const value = (params as Record<string, unknown>)[key];
  return typeof value === "string" ? value : null;
}

/**
 * The refusal for a `call` of `op` with `params`: the operation's permission, then for `sessions.transcript` the
 * session's `transcript.read` (`main` is the workspace's main session, null when it has none) and for `files.read` the
 * declared paths. Null when the call may go on; the server checks again.
 */
export function callDenied(
  grants: readonly Permission[],
  op: PluginOperation,
  params: unknown,
  main: string | null,
): PluginBridgeError | null {
  const session = op === "sessions.transcript" ? stringParam(params, "session") : null;
  const path = op === "files.read" ? stringParam(params, "path") : null;
  return (
    permissionDenied(grants, op) ??
    (session === null ? null : transcriptDenied(grants, session, main)) ??
    (path === null ? null : fileDenied(grants, path))
  );
}

/**
 * Whether `openUrl` may open `url`: https (or the host's loopback over http), no userinfo, and an origin a granted
 * `links` permission names.
 */
export function linkAllowed(grants: readonly Permission[], url: string): boolean {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return false;
  }
  // The host's own loopback over http, with a port: where a tool of the user's (lavish-axi) serves its pages.
  const loopback =
    parsed.protocol === "http:" &&
    (parsed.hostname === "localhost" || parsed.hostname === "127.0.0.1") &&
    parsed.port !== "";
  if (
    !(parsed.protocol === "https:" || loopback) ||
    parsed.username !== "" ||
    parsed.password !== ""
  ) {
    return false;
  }
  const origin = parsed.origin.toLowerCase();
  return grants.some(
    (grant) =>
      grant.kind === "links" && grant.origins.some((granted) => granted.toLowerCase() === origin),
  );
}

/** What `actionDenied` reads of a `PluginBridgeAction`: its name, and the page `openUrl` opens. */
export type ActionToCheck =
  | { readonly a: "setBadge" | "setSubtitle" | "openSettings" | "openArtifact" | "cite" }
  | { readonly a: "openUrl"; readonly url: string };

/**
 * The refusal for `action`: `openArtifact` needs `artifacts.read`, `cite` needs `chat.cite`, `openUrl` a `links` origin;
 * badge, subtitle and `openSettings` are open to all.
 */
export function actionDenied(
  grants: readonly Permission[],
  action: ActionToCheck,
): PluginBridgeError | null {
  switch (action.a) {
    case "setBadge":
    case "setSubtitle":
    case "openSettings":
      return null;
    case "openArtifact":
      return grants.some((grant) => grant.kind === "artifacts.read")
        ? null
        : {
            code: "permission_denied",
            message: "openArtifact needs the artifacts.read permission, which was not allowed.",
          };
    case "cite":
      return grants.some((grant) => grant.kind === "chat.cite")
        ? null
        : {
            code: "permission_denied",
            message: "cite needs the chat.cite permission, which was not allowed.",
          };
    case "openUrl":
      return linkAllowed(grants, action.url)
        ? null
        : { code: "permission_denied", message: "This screen was not allowed to open that page." };
  }
}

/** The topics of `topics` that `grants` do not open. */
export function ungrantedTopics(
  grants: readonly Permission[],
  topics: readonly PluginTopic[],
): PluginTopic[] {
  return topics.filter((topic) => {
    const needed = TOPIC_PERMISSIONS[topic];
    return needed.length > 0 && !grants.some((grant) => needed.includes(grant.kind));
  });
}

/** The refusal of a `subscribe` for topics the grants do not open; null when every topic is open. */
export function subscribeDenied(
  grants: readonly Permission[],
  topics: readonly PluginTopic[],
): PluginBridgeError | null {
  const denied = ungrantedTopics(grants, topics);
  if (denied.length === 0) {
    return null;
  }
  return {
    code: "permission_denied",
    message: `subscribe to ${denied.join(", ")} needs a permission that was not allowed (${denied
      .map((topic) => TOPIC_PERMISSIONS[topic].join(" or "))
      .join("; ")}).`,
  };
}
