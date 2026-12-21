import { serve } from "@overlord/api/testing/fakeOverlordd";
import type { VaultView } from "@overlord/api/vault";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { timeLeft, VaultPane } from "./VaultPane";

const NOW_S = Date.now() / 1000;

const WINDOW: VaultView["windows"][number] = {
  node: "n-1",
  node_name: "laptop",
  opened_by: "SoggyHawking",
  opened_ts: NOW_S - 10 * 60,
  provider: "1password",
  reason: "rotate the staging database password",
  until_ts: NOW_S + 2 * 3600 + 5 * 60 + 30,
  via: "biometric",
};

const LAPTOP: VaultView["nodes"][number] = {
  capabilities: ["exec", "vault:1password"],
  name: "laptop",
  node: "n-1",
  on_central_release: true,
  online: true,
  upgrade: null,
  version: "10.2.0",
};

const CREATED: VaultView["writes"][number] = {
  error: null,
  fields: ["client_id", "client_secret"],
  node: "loup-laptop-vault",
  outcome: "ok",
  provider: "1password",
  session: "SoggyHawking",
  tickets: ["vault-write-tool"],
  title: "Qonto API",
  ts: NOW_S - 5 * 60,
  vault: "Loup",
};

const REFUSED: VaultView["writes"][number] = {
  ...CREATED,
  error: "denied: Touch ID was cancelled",
  node: null,
  outcome: "refused",
  provider: "bitwarden",
  session: null,
  tickets: [],
  title: "Stripe live key",
  ts: NOW_S - 20 * 60,
};

const FAILED: VaultView["writes"][number] = {
  ...CREATED,
  error: "op: item create failed",
  outcome: "error",
  title: "Brevo SMTP",
  ts: NOW_S - 40 * 60,
};

const OPEN: VaultView = { nodes: [LAPTOP], windows: [WINDOW], writes: [] };
const NONE: VaultView = {
  nodes: [{ ...LAPTOP, capabilities: [], online: false }],
  windows: [],
  writes: [],
};

function draw() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <VaultPane />
    </QueryClientProvider>,
  );
}

describe("Settings → Vault", () => {
  it("says it is reading until the vault is read", () => {
    serve({ "GET /api/vault": () => OPEN });
    draw();
    expect(screen.getByText("Reading the vault…")).toBeTruthy();
  });

  it("with no window and no vault, says how a window is opened, and how a node offers a vault", async () => {
    serve({ "GET /api/vault": () => NONE });
    draw();
    expect(await screen.findByText(/^No window is open/u)).toBeTruthy();
    expect(screen.getByText(/Touch ID on the Mac's vault node/u)).toBeTruthy();
    expect(screen.getByText("unlock_vault")).toBeTruthy();
    expect(screen.getByText(/has run on the Mac/u).textContent).toMatch(
      /overlord-mac-node vault setup has run on the Mac, or once the server's SSH fallback/u,
    );
    const node = within(screen.getByRole("list", { name: "Nodes" }));
    expect(node.getByText("laptop")).toBeTruthy();
    expect(node.getByText("Offline")).toBeTruthy();
    expect(node.getByText("No vault")).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("shows an open window's provider, node, asking session, reason, how it opened and time left", async () => {
    serve({ "GET /api/vault": () => OPEN });
    draw();
    const row = within(
      within(await screen.findByRole("list", { name: "Open windows" })).getByRole("listitem"),
    );
    expect(row.getByText("1Password")).toBeTruthy();
    expect(row.getByText("on laptop")).toBeTruthy();
    expect(row.getByText("SoggyHawking")).toBeTruthy();
    expect(row.getByText("rotate the staging database password")).toBeTruthy();
    expect(row.getByText(/opened with Touch ID/u)).toBeTruthy();
    expect(row.getByText("2h 5m left")).toBeTruthy();
    expect(row.getByText(/^until/u).querySelector("time")).toBeTruthy();
    const nodes = within(screen.getByRole("list", { name: "laptop's vaults" }));
    expect(nodes.getByText("1Password")).toBeTruthy();
    expect(screen.queryByText(/has run on the Mac/u)).toBeNull();
  });

  it("shows each node's release, and a move to the central's that runs or failed", async () => {
    serve({
      "GET /api/vault": () => ({
        writes: [],
        windows: [],
        nodes: [
          { ...LAPTOP, capabilities: [] },
          {
            ...LAPTOP,
            capabilities: [],
            name: "studio",
            node: "n-2",
            on_central_release: false,
            upgrade: { at: NOW_S, detail: null, state: "restarting", version: "10.2.0" },
            version: "10.1.0",
          },
          {
            ...LAPTOP,
            capabilities: [],
            name: "build",
            node: "n-3",
            on_central_release: false,
            upgrade: {
              at: NOW_S,
              detail:
                "the upgrade unit overlord-upgrade.path did not start overlord-upgrade.service within 30s",
              state: "failed",
              version: "10.2.0",
            },
            version: "10.1.0",
          },
        ],
      }),
    });
    draw();
    const list = within(await screen.findByRole("list", { name: "Nodes" }));
    const row = (name: string) => within(list.getByText(name).closest("li") as HTMLElement);
    expect(row("laptop").getByText("Overlord 10.2.0")).toBeTruthy();
    expect(row("laptop").queryByText(/Restarting|Could not move/u)).toBeNull();
    expect(
      row("studio").getByText(
        "Overlord 10.1.0 · Restarting into 10.2.0 once its sessions' turns end…",
      ),
    ).toBeTruthy();
    expect(row("build").getByText("Overlord 10.1.0")).toBeTruthy();
    expect(
      row("build").getByText(/^Could not move to 10\.2\.0: the upgrade unit/u).textContent,
    ).toMatch(/tries again on its next connection\.$/u);
  });

  it("says why the vault could not be read when overlordd refuses it", async () => {
    serve({
      "GET /api/vault": () => Response.json({ error: "vault is down" }, { status: 500 }),
    });
    draw();
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toBe("Vault not readvault is down");
    expect(screen.queryByText("Reading the vault…")).toBeNull();
  });
});

describe("a window's time left", () => {
  const AT = 1_000_000_000;
  it("reads in hours and minutes, minutes alone under an hour", () => {
    expect(timeLeft(AT + (3 * 3600 + 59 * 60 + 59) * 1000, AT)).toBe("3h 59m left");
    expect(timeLeft(AT + 42 * 60_000, AT)).toBe("42m left");
  });

  it("says under a minute in its last minute, and closing once past its deadline", () => {
    expect(timeLeft(AT + 30_000, AT)).toBe("Under a minute left");
    expect(timeLeft(AT, AT)).toBe("Closing");
  });
});
