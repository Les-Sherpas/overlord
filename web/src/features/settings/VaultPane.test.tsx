import { serve } from "@overlord/api/testing/fakeOverlordd";
import type { VaultView } from "@overlord/api/vault";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { timeLeft, VaultPane } from "./VaultPane";

const NOW_S = Date.now() / 1000;

const GRANT: VaultView["grants"][number] = {
  grant: "g-1",
  node: "n-1",
  node_name: "laptop",
  opened_ts: NOW_S - 10 * 60,
  provider: "1password",
  reason: "rotate the staging database password",
  session: "SoggyHawking",
  until_ts: NOW_S + 2 * 3600 + 5 * 60 + 30,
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

const OPEN: VaultView = { grants: [GRANT], nodes: [LAPTOP] };
const NONE: VaultView = { grants: [], nodes: [{ ...LAPTOP, capabilities: [], online: false }] };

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

  it("with no grant and no vault, says how a grant is asked and approved, and how a node offers a vault", async () => {
    serve({ "GET /api/vault": () => NONE });
    draw();
    expect(await screen.findByText(/^No grant is open/u)).toBeTruthy();
    expect(screen.getByText(/Touch ID on the Mac node/u)).toBeTruthy();
    expect(screen.getByText("credential_grant")).toBeTruthy();
    expect(screen.getByText(/is installed and signed in there/u).textContent).toMatch(
      /op \(1Password\) or bw \(Bitwarden\)/u,
    );
    const node = within(screen.getByRole("list", { name: "Nodes" }));
    expect(node.getByText("laptop")).toBeTruthy();
    expect(node.getByText("Offline")).toBeTruthy();
    expect(node.getByText("No vault")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Revoke/u })).toBeNull();
  });

  it("shows an open grant's provider, node, asking session, reason and time left", async () => {
    serve({ "GET /api/vault": () => OPEN });
    draw();
    const row = within(
      within(await screen.findByRole("list", { name: "Open grants" })).getByRole("listitem"),
    );
    expect(row.getByText("1Password")).toBeTruthy();
    expect(row.getByText("on laptop")).toBeTruthy();
    expect(row.getByText("SoggyHawking")).toBeTruthy();
    expect(row.getByText("rotate the staging database password")).toBeTruthy();
    expect(row.getByText("2h 5m left")).toBeTruthy();
    expect(row.getByText(/^until/u).querySelector("time")).toBeTruthy();
    const nodes = within(screen.getByRole("list", { name: "laptop's vaults" }));
    expect(nodes.getByText("1Password")).toBeTruthy();
    expect(screen.queryByText(/is installed and signed in there/u)).toBeNull();
  });

  it("revokes a grant once confirmed, then shows the vault overlordd answers", async () => {
    let revoked = false;
    const calls = serve({
      "GET /api/vault": () => (revoked ? { ...OPEN, grants: [] } : OPEN),
      "POST /api/vault/grants/:grant/revoke": () => {
        revoked = true;
        return { ...OPEN, grants: [] };
      },
    });
    draw();
    await userEvent.click(
      await screen.findByRole("button", { name: "Revoke the 1Password grant on laptop" }),
    );
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog.textContent).toContain("laptop drops its 1Password session now");
    expect(calls.some((c) => c.method === "POST")).toBe(false);
    await userEvent.click(within(dialog).getByRole("button", { name: "Revoke" }));
    expect(await screen.findByText(/^No grant is open/u)).toBeTruthy();
    expect(calls.filter((c) => c.method === "POST").map((c) => c.path)).toEqual([
      "/api/vault/grants/g-1/revoke",
    ]);
  });

  it("leaves the grant open when the confirmation is cancelled", async () => {
    const calls = serve({ "GET /api/vault": () => OPEN });
    draw();
    await userEvent.click(
      await screen.findByRole("button", { name: "Revoke the 1Password grant on laptop" }),
    );
    await userEvent.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Cancel" }),
    );
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(calls.every((c) => c.method === "GET")).toBe(true);
    expect(screen.getByRole("list", { name: "Open grants" })).toBeTruthy();
  });

  it("says why a revoke was refused and reads the vault again", async () => {
    const calls = serve({
      "GET /api/vault": () => OPEN,
      "POST /api/vault/grants/:grant/revoke": () =>
        Response.json({ error: "laptop is not connected" }, { status: 503 }),
    });
    draw();
    await userEvent.click(
      await screen.findByRole("button", { name: "Revoke the 1Password grant on laptop" }),
    );
    await userEvent.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Revoke" }),
    );
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Grant not revoked");
    expect(alert.textContent).toContain("laptop is not connected");
    await waitFor(() => expect(calls.filter((c) => c.method === "GET").length).toBe(2));
  });

  it("shows each node's release, and a move to the central's that runs or failed", async () => {
    serve({
      "GET /api/vault": () => ({
        grants: [],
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

describe("a grant's time left", () => {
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
