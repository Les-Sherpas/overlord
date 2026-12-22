import type { McpServer } from "@overlord/api/client/types.gen";
import { invalidateTopics } from "@overlord/api/shell/changes";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { Announce } from "@overlord/core/settings/announce";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, type Mock, vi } from "vitest";
import { McpServers } from "./McpServers";

const AUTHORIZE = "https://as.test/authorize?client_id=c&state=s";

const server = (o: Partial<McpServer> & Pick<McpServer, "name">): McpServer => ({
  args: [],
  checking: false,
  enabled: true,
  envNames: [],
  headerNames: [],
  loginable: false,
  managed: false,
  state: "mounted",
  transport: "http",
  ...o,
});

let servers: McpServer[] = [];
let authorize = AUTHORIZE;
let refusal: string | null = null;
let loginRefusal: string | null = null;
let calls: Call[] = [];
let queryClient: QueryClient;
let announced: Mock<(text: string) => void>;

beforeEach(() => {
  authorize = AUTHORIZE;
  refusal = null;
  loginRefusal = null;
  servers = [
    server({ managed: true, name: "overlord", url: "http://x/api/mcp" }),
    server({ name: "exa", url: "https://exa.test/mcp" }),
    server({
      loginable: true,
      name: "notion",
      url: "https://notion.test/mcp",
    }),
    server({
      loginable: true,
      name: "linear",
      state: "needs-login",
      url: "https://linear.test/mcp",
    }),
    server({
      error: "HTTP 502 Bad Gateway",
      name: "calcom",
      state: "error",
      url: "https://cal.test/mcp",
    }),
    server({
      checking: true,
      name: "slow",
      state: "checking",
      url: "https://slow.test/mcp",
    }),
    server({
      args: ["-y", "pkg"],
      command: "npx",
      enabled: false,
      name: "local",
      state: "disabled",
      transport: "stdio",
    }),
  ];
  calls = serve({
    "GET /api/mcp-servers": () => ({ servers }),
    "POST /api/mcp-auth/login": ({ body }) => {
      if (loginRefusal !== null) {
        return Response.json({ error: loginRefusal }, { status: 502 });
      }
      return { server: (body as { server: string }).server, url: authorize };
    },
    "POST /api/mcp-auth/redirect": ({ body }) => {
      const { address, server: name } = body as { address: string; server: string };
      if (!address.includes("state=s")) {
        return Response.json(
          { error: "That address belongs to another login (its state is not this one's)" },
          { status: 400 },
        );
      }
      return { server: name };
    },
    "POST /api/mcp-servers": ({ body }) => {
      if (refusal !== null) {
        return Response.json({ error: refusal }, { status: 409 });
      }
      const name = (body as { name: string }).name;
      servers = [...servers, server({ name, transport: "stdio" })];
      return { name };
    },
    "POST /api/mcp-servers/enabled": ({ body }) => {
      const { enabled, name } = body as { enabled: boolean; name: string };
      servers = servers.map((s) =>
        s.name === name ? { ...s, enabled, state: enabled ? "mounted" : "disabled" } : s,
      );
      return { name };
    },
    "POST /api/mcp-servers/remove": ({ body }) => {
      const name = (body as { name: string }).name;
      servers = servers.filter((s) => s.name !== name);
      return { name };
    },
  });
  announced = vi.fn();
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <Announce.Provider value={announced}>
        <McpServers />
      </Announce.Provider>
    </QueryClientProvider>,
  );
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function item(name: string): Promise<HTMLElement> {
  const label = await screen.findByText(name);
  const li = label.closest("li");
  if (li === null) {
    throw new Error(`${name} is in no list item`);
  }
  return li;
}

/** The words of a row's status dot. */
function status(row: HTMLElement): string | null {
  return within(row).getByRole("img").getAttribute("aria-label");
}

describe("the MCP servers section", () => {
  it("dots where each server stands after its name, in words, omp's error included, a server switched off not as a fault", async () => {
    const overlord = await item("overlord");
    expect(status(overlord)).toBe("Mounted");
    expect(within(overlord).queryByRole("button")).toBeNull();
    expect(within(overlord).queryByRole("switch")).toBeNull();
    expect(status(await item("exa"))).toBe("Mounted");
    const notion = await item("notion");
    expect(status(notion)).toBe("Mounted");
    // Its state is also written for a touch screen, where nothing hovers; the dot already names it to a screen reader.
    expect(within(notion).getByText("Mounted").getAttribute("aria-hidden")).toBe("true");
    expect(status(await item("linear"))).toBe("Not mounted: login needed");
    const calcom = await item("calcom");
    expect(status(calcom)).toBe("Not mounted: HTTP 502 Bad Gateway");
    expect(within(calcom).getByText("HTTP 502 Bad Gateway")).toBeTruthy();
    const local = await item("local");
    expect(status(local)).toBe("Off: switched off, not mounted");
    expect(
      within(local).getByRole("switch", { name: "local enabled" }).getAttribute("aria-checked"),
    ).toBe("false");
    expect(within(local).getByText("npx -y pkg")).toBeTruthy();
  });

  it("counts the tools on every row, stdio and http alike, a dash until omp has listed them", async () => {
    const local = await item("local");
    servers = servers.map((s) =>
      s.name === "local" ? { ...s, tools: 4 } : s.name === "exa" ? { ...s, tools: 1 } : s,
    );
    await act(async () => {
      await invalidateTopics(queryClient, "/p", ["mcp-auth"]);
    });
    await waitFor(() => expect(within(local).getByText("4 tools")).toBeTruthy());
    expect(within(await item("exa")).getByText("1 tool")).toBeTruthy();
    for (const name of ["overlord", "notion", "linear", "calcom", "slow"]) {
      expect(within(await item(name)).getByText("— tools")).toBeTruthy();
    }
  });

  it("lists every server at once, a server omp has not answered for yet as checking, and updates that row when omp answers", async () => {
    const slow = await item("slow");
    expect(status(slow)).toBe("Checking…");
    expect(status(await item("exa"))).toBe("Mounted");
    servers = servers.map((s) =>
      s.name === "slow" ? { ...s, checking: false, state: "mounted", tools: 3 } : s,
    );
    await act(async () => {
      await invalidateTopics(queryClient, "/p", ["mcp-auth"]);
    });
    await waitFor(() => expect(status(slow)).toBe("Mounted"));
    expect(within(slow).getByText("3 tools")).toBeTruthy();
  });

  it("shows a kept answer while omp is asked again", async () => {
    const exa = await item("exa");
    servers = servers.map((s) => (s.name === "exa" ? { ...s, checking: true, tools: 5 } : s));
    await act(async () => {
      await invalidateTopics(queryClient, "/p", ["mcp-auth"]);
    });
    await waitFor(() => expect(within(exa).getByText("5 tools · Checking again…")).toBeTruthy());
    expect(status(exa)).toBe("Mounted");
  });

  it("lines every row's controls up in the same three slots: login (kept empty when none), Remove, the switch last", async () => {
    for (const name of ["exa", "notion", "linear", "calcom", "slow", "local"]) {
      const controls = within(await item(name)).getByRole("group", { name: `${name} controls` });
      const [login, remove, enabled, ...rest] = Array.from(controls.children).filter(
        // The switch's own hidden input is fixed-positioned, out of the grid.
        (child) => child.getAttribute("aria-hidden") !== "true",
      );
      expect(rest).toEqual([]);
      expect(login?.tagName).toBe("DIV");
      expect(remove?.getAttribute("aria-label")).toBe(`Remove ${name}`);
      expect(enabled?.getAttribute("role")).toBe("switch");
    }
    const exaLogin = within(await item("exa")).getByRole("group", {
      name: "exa controls",
    }).firstElementChild;
    expect(exaLogin?.childElementCount).toBe(0);
  });

  it("offers a login button only where a login is needed, and Log in again in the menu of a logged-in server", async () => {
    expect(within(await item("linear")).getByRole("button", { name: "Log in" })).toBeTruthy();
    const notion = await item("notion");
    expect(within(notion).queryByRole("button", { name: /Log in/u })).toBeNull();
    expect(
      within(await item("exa")).queryByRole("button", { name: /Log in|More actions/u }),
    ).toBeNull();
    const tab = { close: vi.fn(), location: { href: "" }, opener: window as Window | null };
    vi.stubGlobal(
      "open",
      vi.fn(() => tab),
    );
    within(notion).getByRole("button", { name: "More actions for notion" }).focus();
    await userEvent.keyboard("{Enter}");
    const again = await screen.findByRole("menuitem", { name: "Log in again" });
    await waitFor(() => expect(document.activeElement).toBe(again));
    await userEvent.keyboard("{Enter}");
    await waitFor(() => expect(tab.location.href).toBe(AUTHORIZE));
    expect(calls.filter((c) => c.path === "/api/mcp-auth/login").at(-1)?.body).toEqual({
      server: "notion",
    });
  });

  it("starts a login: overlordd's authorization URL opens in the tab the click opened", async () => {
    const tab = { close: vi.fn(), location: { href: "" }, opener: window as Window | null };
    const open = vi.fn(() => tab);
    vi.stubGlobal("open", open);
    await userEvent.click(within(await item("linear")).getByRole("button", { name: "Log in" }));
    await waitFor(() => expect(tab.location.href).toBe(AUTHORIZE));
    expect(tab.opener).toBeNull();
    expect(open).toHaveBeenCalledWith("", "_blank");
    expect(tab.close).not.toHaveBeenCalled();
  });

  it("opens no authorization page that is not a web address", async () => {
    authorize = "javascript:alert(1)";
    const tab = { close: vi.fn(), location: { href: "" } };
    vi.stubGlobal(
      "open",
      vi.fn(() => tab),
    );
    await userEvent.click(within(await item("linear")).getByRole("button", { name: "Log in" }));
    expect((await screen.findByRole("alert")).textContent).toMatch(/no web address/u);
    expect(tab.close).toHaveBeenCalled();
    expect(tab.location.href).toBe("");
  });

  it("announces the login once the stream shows the server mounted", async () => {
    const linear = await item("linear");
    vi.stubGlobal(
      "open",
      vi.fn(() => ({ close: vi.fn(), location: { href: "" } })),
    );
    await userEvent.click(within(linear).getByRole("button", { name: "Log in" }));
    await waitFor(() => expect(calls.some((c) => c.path === "/api/mcp-auth/login")).toBe(true));
    expect(announced).not.toHaveBeenCalled();
    servers = servers.map((s) => (s.name === "linear" ? { ...s, state: "mounted" } : s));
    await act(async () => {
      await invalidateTopics(queryClient, "/p", ["mcp-auth"]);
    });
    await waitFor(() =>
      expect(announced).toHaveBeenCalledWith("Logged in to linear: sessions reload it."),
    );
    const after = await item("linear");
    expect(within(after).queryByRole("button", { name: "Log in" })).toBeNull();
    expect(within(after).getByRole("button", { name: "More actions for linear" })).toBeTruthy();
  });

  it("shows the login omp waits on and hands omp the address a browser elsewhere ended on", async () => {
    await item("linear");
    servers = servers.map((s) =>
      s.name === "linear"
        ? { ...s, login: { paste: true, since: 1, state: "waiting", url: AUTHORIZE } }
        : s,
    );
    await act(async () => {
      await invalidateTopics(queryClient, "/p", ["mcp-auth"]);
    });
    const linear = await item("linear");
    const page = await within(linear).findByRole("link", { name: "Open the login page" });
    expect(page.getAttribute("href")).toBe(AUTHORIZE);
    expect(page.getAttribute("rel")).toBe("noopener noreferrer");
    const field = within(linear).getByLabelText(/Paste that page's address/u);
    const finish = within(linear).getByRole("button", { name: "Finish login" });
    expect(finish.hasAttribute("disabled")).toBe(true);

    await userEvent.type(field, "http://localhost:3334/callback?code=c&state=other");
    await userEvent.click(finish);
    expect(await within(linear).findByText(/belongs to another login/u)).toBeTruthy();

    await userEvent.clear(field);
    await userEvent.type(field, " http://localhost:3334/callback?code=c&state=s ");
    await userEvent.click(finish);
    await waitFor(() =>
      expect(announced).toHaveBeenCalledWith("Sent to omp: finishing the linear login."),
    );
    expect(within(linear).queryByText(/belongs to another login/u)).toBeNull();
    expect(calls.filter((c) => c.path === "/api/mcp-auth/redirect").at(-1)?.body).toEqual({
      address: "http://localhost:3334/callback?code=c&state=s",
      server: "linear",
    });
  });

  it("offers no address field when omp's redirect does not come back to overlordd's machine", async () => {
    await item("linear");
    servers = servers.map((s) =>
      s.name === "linear"
        ? { ...s, login: { paste: false, since: 1, state: "waiting", url: AUTHORIZE } }
        : s,
    );
    await act(async () => {
      await invalidateTopics(queryClient, "/p", ["mcp-auth"]);
    });
    const linear = await item("linear");
    expect(await within(linear).findByRole("link", { name: "Open the login page" })).toBeTruthy();
    expect(within(linear).queryByRole("button", { name: "Finish login" })).toBeNull();
  });

  it("shows on the row why a login failed: omp's words, or why it could not start", async () => {
    await item("linear");
    servers = servers.map((s) =>
      s.name === "linear"
        ? {
            ...s,
            login: { error: "OAuth flow timed out. Please try again.", since: 1, state: "failed" },
          }
        : s,
    );
    await act(async () => {
      await invalidateTopics(queryClient, "/p", ["mcp-auth"]);
    });
    const linear = await item("linear");
    expect(
      await within(linear).findByText("Login failed: OAuth flow timed out. Please try again."),
    ).toBeTruthy();

    const tab = { close: vi.fn(), location: { href: "" } };
    vi.stubGlobal(
      "open",
      vi.fn(() => tab),
    );
    loginRefusal = "linear: client_id required";
    await userEvent.click(within(linear).getByRole("button", { name: "Log in" }));
    expect(
      await within(linear).findByText("Login failed: linear: client_id required"),
    ).toBeTruthy();
    expect(tab.close).toHaveBeenCalled();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("disables and enables a server with its switch", async () => {
    const exa = await item("exa");
    await userEvent.click(within(await item("exa")).getByRole("switch", { name: "exa enabled" }));
    await waitFor(() => expect(announced).toHaveBeenCalledWith("Disabled exa."));
    await waitFor(() => expect(status(exa)).toBe("Off: switched off, not mounted"));
    await userEvent.click(within(await item("exa")).getByRole("switch", { name: "exa enabled" }));
    await waitFor(() => expect(announced).toHaveBeenCalledWith("Enabled exa."));
  });

  it("puts Overlord's own server in its own list above the others, whatever mcp.json's order", async () => {
    servers = [...servers.filter((s) => !s.managed), ...servers.filter((s) => s.managed)];
    await act(async () => {
      await invalidateTopics(queryClient, "/p", ["mcp-auth"]);
    });
    const own = await screen.findByRole("list", { name: "Overlord's MCP server" });
    const others = screen.getByRole("list", { name: "MCP servers" });
    expect(within(own).getByText("overlord")).toBeTruthy();
    expect(within(others).queryByText("overlord")).toBeNull();
    expect(own.compareDocumentPosition(others) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("removes a server after the confirmation and not before", async () => {
    await userEvent.click(within(await item("exa")).getByRole("button", { name: "Remove exa" }));
    expect(calls.some((c) => c.path === "/api/mcp-servers/remove")).toBe(false);
    await userEvent.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove" }),
    );
    await waitFor(() => expect(screen.queryByText("exa")).toBeNull());
    expect(calls.filter((c) => c.path === "/api/mcp-servers/remove")).toEqual([
      expect.objectContaining({ body: { name: "exa" } }),
    ]);
  });

  it("adds a command server from the form, and says why a refused one was refused", async () => {
    await userEvent.click(screen.getByRole("button", { name: "Add server" }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add server" }));
    expect(within(dialog).getByText("Name the server.")).toBeTruthy();
    await userEvent.type(within(dialog).getByLabelText("Name"), "discarded");
    await userEvent.click(within(dialog).getByRole("button", { name: "URL" }));
    await userEvent.type(within(dialog).getByLabelText("Token"), "example only");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));

    await userEvent.click(screen.getByRole("button", { name: "Add server" }));
    const reopened = await screen.findByRole("dialog");
    expect(within(reopened).getByLabelText<HTMLInputElement>("Name").value).toBe("");
    expect(within(reopened).queryByText("Name the server.")).toBeNull();
    expect(
      within(reopened).getByRole("button", { name: "Command" }).getAttribute("aria-pressed"),
    ).toBe("true");
    await userEvent.click(within(reopened).getByRole("button", { name: "URL" }));
    expect(within(reopened).getByLabelText<HTMLInputElement>("Token").value).toBe("");
    await userEvent.click(within(reopened).getByRole("button", { name: "Command" }));
    await userEvent.type(within(reopened).getByLabelText("Name"), "docs");
    await userEvent.type(within(reopened).getByLabelText("Command"), "npx");
    await userEvent.type(within(reopened).getByLabelText("Arguments"), "-y pkg");
    refusal = "mcp.json already has a server named “docs”";
    await userEvent.click(within(reopened).getByRole("button", { name: "Add server" }));
    expect(await within(reopened).findByText(/already has a server/u)).toBeTruthy();
    refusal = null;
    await userEvent.click(within(reopened).getByRole("button", { name: "Add server" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await item("docs")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Add server" }));
    const fresh = within(await screen.findByRole("dialog"));
    expect(fresh.getByLabelText<HTMLInputElement>("Name").value).toBe("");
    expect(fresh.getByLabelText<HTMLInputElement>("Command").value).toBe("");
    expect(fresh.getByLabelText<HTMLInputElement>("Arguments").value).toBe("");
    const posted = calls.filter((c) => c.method === "POST" && c.path === "/api/mcp-servers");
    expect(posted.at(-1)?.body).toEqual({
      args: ["-y", "pkg"],
      command: "npx",
      env: {},
      name: "docs",
      transport: "stdio",
    });
  });

  it("adds a URL server with its token", async () => {
    await userEvent.click(screen.getByRole("button", { name: "Add server" }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.type(within(dialog).getByLabelText("Name"), "api");
    await userEvent.click(within(dialog).getByRole("button", { name: "URL" }));
    await userEvent.type(within(dialog).getByLabelText("URL"), "https://x.test/mcp");
    await userEvent.type(within(dialog).getByLabelText("Token"), "tok");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add server" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const posted = calls.filter((c) => c.method === "POST" && c.path === "/api/mcp-servers");
    expect(posted.at(-1)?.body).toEqual({
      headers: {},
      name: "api",
      token: "tok",
      transport: "http",
      url: "https://x.test/mcp",
    });
  });
});
