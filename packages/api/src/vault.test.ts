import { describe, expect, it } from "vitest";
import { type VaultView, vaultCapabilities } from "./vault";

const VIEW: VaultView = {
  nodes: [
    {
      capabilities: [
        "vault:1password",
        "vault:bitwarden",
        "vault-unlock",
        "authenticate:biometric",
      ],
      name: "mac-vault",
      node: "n-1",
      on_central_release: true,
      online: true,
      upgrade: null,
      version: "10.19.0",
    },
  ],
  windows: [],
  writes: [],
};

describe("the vault reads", () => {
  it("keeps only a node's vault capabilities, without their prefix", () => {
    expect(vaultCapabilities(VIEW.nodes[0] as VaultView["nodes"][number])).toEqual([
      "1password",
      "bitwarden",
    ]);
  });
});
