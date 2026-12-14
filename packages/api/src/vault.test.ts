import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { serve } from "./testing/fakeOverlordd";
import { revokeVaultGrant, type VaultView, vaultCapabilities, vaultQuery } from "./vault";

const GRANT = {
  grant: "g-1",
  node: "n-1",
  node_name: "laptop",
  opened_ts: 1_700_000_000,
  provider: "1password",
  reason: "deploy the staging database",
  session: "SoggyHawking",
  until_ts: 1_700_007_200,
} as const;

const VIEW: VaultView = {
  grants: [GRANT],
  nodes: [
    {
      capabilities: ["exec", "vault:1password", "vault:bitwarden"],
      name: "laptop",
      node: "n-1",
      on_central_release: true,
      online: true,
      upgrade: null,
      version: "10.19.0",
    },
  ],
};

describe("the vault reads", () => {
  it("reads the nodes and the open grants", async () => {
    const calls = serve({ "GET /api/vault": () => VIEW });
    await expect(new QueryClient().fetchQuery(vaultQuery)).resolves.toEqual(VIEW);
    expect(calls.map((c) => `${c.method} ${c.path}`)).toEqual(["GET /api/vault"]);
  });

  it("keeps only a node's vault capabilities, without their prefix", () => {
    expect(vaultCapabilities(VIEW.nodes[0] as VaultView["nodes"][number])).toEqual([
      "1password",
      "bitwarden",
    ]);
  });

  it("revokes a grant by its id in the path and answers the vault after", async () => {
    const after: VaultView = { ...VIEW, grants: [] };
    const calls = serve({ "POST /api/vault/grants/:grant/revoke": () => after });
    await expect(revokeVaultGrant("g/1")).resolves.toEqual(after);
    expect(calls).toMatchObject([{ method: "POST", path: "/api/vault/grants/g%2F1/revoke" }]);
  });

  it("rejects with overlordd's reason when the grant is already closed", async () => {
    serve({
      "POST /api/vault/grants/:grant/revoke": () =>
        Response.json({ error: "no open grant g-1" }, { status: 404 }),
    });
    await expect(revokeVaultGrant("g-1")).rejects.toMatchObject({ error: "no open grant g-1" });
  });
});
