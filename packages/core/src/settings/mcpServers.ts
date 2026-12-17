/**
 * Settings' MCP servers: each server of the agent dir's `mcp.json` and where it stands (mounted, disabled, login
 * needed, or an error), with add, remove, enable and disable, and the MCP OAuth login of an HTTP server. A state is
 * omp's own answer: "Mounted" means omp connected the server with what it holds (a token it renewed included), a login
 * needed that omp was refused for want of a login (never done, expired, revoked), "Checking…" that omp has not
 * answered for it yet. overlordd answers the list at once from what omp last said of each server and asks omp again
 * in the background, so a row shows its last answer (`checking`: being asked again) and a hung server never holds the
 * page. The list is read again each time the change stream says mcp.json moved or a login started, failed or completed.
 * Every change reaches the sessions started after it; a running session keeps the servers it mounted until it reloads
 * them.
 *
 * A login is overlordd's: it has omp start one and answers its authorization URL at once, which goes to the target
 * `openTarget` made; the login then shows on the server's row (`login`: waiting, or failed with omp's words) until it
 * completes and the row turns mounted. A browser on overlordd's machine comes back to omp's listener by itself; one on
 * another machine ends on a page that does not load, whose address is pasted back ({@link useMcpServersPage}'s
 * `finish`).
 */
import type { McpServer, McpServerAdd } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  useAddMcpServer,
  useFinishMcpLogin,
  useMcpServers,
  useRemoveMcpServer,
  useSetMcpServerEnabled,
  useStartMcpLogin,
} from "@overlord/api/settings/mcpServers";
import { useContext, useEffect, useState } from "react";
import { Announce } from "./announce";
import { mcpServersCoreText } from "./mcpServers.i18n";

/** Whether `url` is a web page: an authorization server's answer goes nowhere else (no `javascript:`). */
export function webPage(url: string): boolean {
  return URL.canParse(url) && ["http:", "https:"].includes(new URL(url).protocol);
}

/**
 * Where a login's authorization page opens, prepared in the click itself so the platform lets it: `show` gives it the
 * page's address once overlordd answers, `cancel` drops it when the login fails.
 */
export interface LoginTarget {
  readonly show: (url: string) => void;
  readonly cancel: () => void;
}

/**
 * A server's status dot: `up` mounted; `down` not mounted for a fault (a login needed or failed, omp's error); `off`
 * switched off by the user, which is no fault, so it is neutral; `pending` omp has not answered for it yet.
 */
export type ServerStatusTone = "up" | "down" | "off" | "pending";

/**
 * The dot's tone and its words, which name it to a screen reader and on hover, omp's error included; `word` is the
 * state alone, written beside the dot where nothing hovers (a touch screen).
 */
export interface ServerStatus {
  readonly tone: ServerStatusTone;
  readonly label: string;
  readonly word: string;
}

export function serverStatus(server: McpServer): ServerStatus {
  switch (server.state) {
    case "mounted":
      return {
        label: mcpServersCoreText("mounted"),
        tone: "up",
        word: mcpServersCoreText("mounted"),
      };
    case "disabled":
      return {
        label: mcpServersCoreText("offLabel"),
        tone: "off",
        word: mcpServersCoreText("off"),
      };
    case "needs-login":
      return {
        label:
          server.login?.state === "failed"
            ? mcpServersCoreText("loginFailedLabel", { error: server.login.error })
            : mcpServersCoreText("loginNeededLabel"),
        tone: "down",
        word: mcpServersCoreText(server.login?.state === "failed" ? "loginFailed" : "loginNeeded"),
      };
    case "checking":
      return {
        label: mcpServersCoreText("checking"),
        tone: "pending",
        word: mcpServersCoreText("checking"),
      };
    case "error":
      return {
        label:
          server.error === undefined
            ? mcpServersCoreText("notMountedError")
            : mcpServersCoreText("notMountedWhy", { error: server.error }),
        tone: "down",
        word: mcpServersCoreText("notMounted"),
      };
  }
}

/** How many tools omp listed for the server, on every row: a dash until omp has connected it once. */
export function toolsCount(server: McpServer): string {
  if (server.tools === undefined) {
    return mcpServersCoreText("toolsUnknown");
  }
  return mcpServersCoreText("tools", { n: server.tools });
}

/**
 * The login a row offers: `log-in` a button, when a login is needed or the last one failed (`failure`, from
 * {@link loginFailure}); `log-in-again` an entry of the row's menu, for a server that can log in but needs no login;
 * none for a server no MCP OAuth login applies to.
 */
export function loginAction(
  server: McpServer,
  failure: string | null,
): "log-in" | "log-in-again" | null {
  if (!server.loginable) {
    return null;
  }
  return server.state === "needs-login" || failure !== null ? "log-in" : "log-in-again";
}

/** Where a server runs: its command line, or its URL. */
export function serverTarget(server: McpServer): string {
  if (server.url !== undefined) {
    return server.url;
  }
  return [server.command, ...server.args].filter((p) => p !== undefined && p !== "").join(" ");
}

/** Whether the list now shows `waiting`'s server mounted, which it was not when the login started. */
function connectedAgain(waiting: McpServer | null, servers: readonly McpServer[] | undefined) {
  return (
    waiting !== null &&
    waiting.state !== "mounted" &&
    servers?.some((s) => s.name === waiting.name && s.state === "mounted") === true
  );
}

/** Whether the list shows the login to `waiting`'s server failed. */
function loginFailed(waiting: McpServer | null, servers: readonly McpServer[] | undefined) {
  return (
    waiting !== null &&
    servers?.some((s) => s.name === waiting.name && s.login?.state === "failed") === true
  );
}

/**
 * Why the last login step of `server` on this page failed, shown on its row: a refused start or a refused pasted
 * address from this page, else the failure overlordd keeps (omp's words). None while a login waits.
 */
export function loginFailure(server: McpServer, mine: string | undefined): string | null {
  if (server.login?.state === "waiting") {
    return mine ?? null;
  }
  return mine ?? (server.login?.state === "failed" ? server.login.error : null);
}

/** The MCP servers page's state: the list, its writes and the failure of the last one. */
export function useMcpServersPage(openTarget: () => LoginTarget) {
  const announce = useContext(Announce);
  const [waiting, setWaiting] = useState<McpServer | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [rowFailures, setRowFailures] = useState<Readonly<Record<string, string>>>({});
  const read = useMcpServers();
  const servers = read.data?.servers;
  const back = connectedAgain(waiting, servers);
  const failed = loginFailed(waiting, servers);
  useEffect(() => {
    if (back && waiting !== null) {
      setWaiting(null);
      announce(mcpServersCoreText("loggedIn", { name: waiting.name }));
    } else if (failed) {
      setWaiting(null);
    }
  }, [announce, back, failed, waiting]);
  const rowFailed = (name: string, e: unknown) =>
    setRowFailures((was) => ({ ...was, [name]: messageOf(e) }));
  const rowCleared = (name: string) =>
    setRowFailures((was) => Object.fromEntries(Object.entries(was).filter(([n]) => n !== name)));
  const pageFailed = (e: unknown) => setFailure(messageOf(e));
  const login = useStartMcpLogin<LoginTarget>({
    onFailed: (e, was, target) => {
      target.cancel();
      rowFailed(was.name, e);
    },
    onStarted: (started, was, target) => {
      if (!webPage(started.url)) {
        target.cancel();
        setFailure(
          mcpServersCoreText("authPageNotWeb", { server: started.server, url: started.url }),
        );
        return;
      }
      setFailure(null);
      setWaiting(was);
      target.show(started.url);
    },
  });
  const finish = useFinishMcpLogin({
    onFailed: (e, server) => rowFailed(server, e),
    onRelayed: ({ server }) => {
      rowCleared(server);
      announce(mcpServersCoreText("sentToOmp", { server }));
    },
  });
  const add = useAddMcpServer({
    onAdded: (name) => {
      setFailure(null);
      announce(mcpServersCoreText("added", { name }));
    },
    onFailed: pageFailed,
  });
  const remove = useRemoveMcpServer({
    onFailed: pageFailed,
    onRemoved: (name) => {
      setFailure(null);
      announce(mcpServersCoreText("removed", { name }));
    },
  });
  const enable = useSetMcpServerEnabled({
    onFailed: pageFailed,
    onSet: (name, enabled) => {
      setFailure(null);
      announce(mcpServersCoreText(enabled ? "enabled" : "disabled", { name }));
    },
  });
  return {
    add: (body: McpServerAdd, onDone: () => void) => add.mutate(body, { onSuccess: onDone }),
    adding: add.isPending,
    busy: login.isPending || remove.isPending || enable.isPending,
    clearFailure: () => setFailure(null),
    failure,
    finish: (server: string, address: string) => {
      rowCleared(server);
      finish.mutate({ address, server });
    },
    finishing: finish.isPending,
    login: (was: McpServer) => {
      rowCleared(was.name);
      login.mutate({ target: openTarget(), was });
    },
    loginFailure: (server: McpServer) => loginFailure(server, rowFailures[server.name]),
    readError: read.error === null ? null : messageOf(read.error),
    remove: (name: string) => remove.mutate(name),
    servers,
    setEnabled: (name: string, enabled: boolean) => enable.mutate({ enabled, name }),
  };
}

/** The fields of the add form. */
export type McpServerForm = {
  readonly name: string;
  readonly transport: "stdio" | "http";
  readonly command: string;
  readonly args: string;
  readonly cwd: string;
  readonly env: string;
  readonly url: string;
  readonly headers: string;
  readonly token: string;
};

export const EMPTY_MCP_SERVER_FORM: McpServerForm = {
  args: "",
  command: "",
  cwd: "",
  env: "",
  headers: "",
  name: "",
  token: "",
  transport: "stdio",
  url: "",
};

/** Words split on whitespace, a `"…"` or `'…'` run kept whole with its quotes dropped. */
export function splitArgs(text: string): string[] {
  const words: string[] = [];
  for (const m of text.matchAll(/"([^"]*)"|'([^']*)'|(\S+)/gu)) {
    words.push(m[1] ?? m[2] ?? m[3] ?? "");
  }
  return words;
}

/** `KEY=value` lines (or `Name: value` for headers, per `separator`) as an object; the line that has none is named. */
export function pairsOf(
  text: string,
  separator: "=" | ":",
): { readonly pairs: Record<string, string> } | { readonly bad: string } {
  const pairs: Record<string, string> = {};
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (line === "") {
      continue;
    }
    const at = line.indexOf(separator);
    const key = at < 0 ? "" : line.slice(0, at).trim();
    if (key === "") {
      return { bad: line };
    }
    pairs[key] = line.slice(at + 1).trim();
  }
  return { pairs };
}

/** The request the form makes, or what is wrong with it. */
export function mcpServerBody(
  form: McpServerForm,
): { readonly body: McpServerAdd } | { readonly error: string } {
  const name = form.name.trim();
  if (name === "") {
    return { error: mcpServersCoreText("nameIt") };
  }
  if (form.transport === "stdio") {
    if (form.command.trim() === "") {
      return { error: mcpServersCoreText("giveCommand") };
    }
    const env = pairsOf(form.env, "=");
    if ("bad" in env) {
      return { error: mcpServersCoreText("badEnv", { line: env.bad }) };
    }
    const cwd = form.cwd.trim();
    return {
      body: {
        args: splitArgs(form.args),
        command: form.command.trim(),
        ...(cwd === "" ? {} : { cwd }),
        env: env.pairs,
        name,
        transport: "stdio",
      },
    };
  }
  if (form.url.trim() === "") {
    return { error: mcpServersCoreText("giveUrl") };
  }
  const headers = pairsOf(form.headers, ":");
  if ("bad" in headers) {
    return { error: mcpServersCoreText("badHeader", { line: headers.bad }) };
  }
  const token = form.token.trim();
  return {
    body: {
      headers: headers.pairs,
      name,
      ...(token === "" ? {} : { token }),
      transport: "http",
      url: form.url.trim(),
    },
  };
}
