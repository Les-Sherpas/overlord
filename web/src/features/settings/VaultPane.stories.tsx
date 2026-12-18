import type { VaultView } from "@overlord/api/vault";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, screen, userEvent, within } from "storybook/test";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { VaultPane } from "./VaultPane";

const NOW_S = Date.now() / 1000;

/** Two Macs that can open a vault (one offline), a Linux box that cannot, and two grants open on the first Mac. */
const POPULATED: VaultView = {
  grants: [
    {
      grant: "g-1",
      node: "n-laptop",
      node_name: "laptop",
      opened_ts: NOW_S - 25 * 60,
      provider: "1password",
      reason: "Rotate the staging database password and update the deploy secret",
      session: "SoggyHawking",
      until_ts: NOW_S + 95 * 60,
    },
    {
      grant: "g-2",
      node: "n-laptop",
      node_name: "laptop",
      opened_ts: NOW_S - 5 * 3600,
      provider: "bitwarden",
      reason: "Read the Stripe test key for the billing e2e run",
      session: "CalmTuring",
      until_ts: NOW_S + 40,
    },
  ],
  nodes: [
    {
      capabilities: ["exec", "vault:1password", "vault:bitwarden"],
      name: "laptop",
      node: "n-laptop",
      on_central_release: true,
      online: true,
      upgrade: null,
      version: "10.19.0",
    },
    {
      capabilities: ["vault:1password"],
      name: "studio",
      node: "n-studio",
      on_central_release: false,
      online: true,
      upgrade: { at: NOW_S - 20, detail: null, state: "installing", version: "10.19.0" },
      version: "10.18.0",
    },
    {
      capabilities: ["exec"],
      name: "build",
      node: "n-build",
      on_central_release: false,
      online: true,
      upgrade: {
        at: NOW_S - 600,
        detail:
          "the upgrade unit overlord-upgrade.path did not start overlord-upgrade.service within 30s",
        state: "failed",
        version: "10.19.0",
      },
      version: "10.18.0",
    },
  ],
};

/** One Linux node, no vault anywhere, nothing open. */
const EMPTY: VaultView = {
  grants: [],
  nodes: [
    {
      capabilities: ["exec"],
      name: "build",
      node: "n-build",
      on_central_release: true,
      online: true,
      upgrade: null,
      version: null,
    },
  ],
};

const meta = {
  title: "Organisms/Settings/VaultPane",
  component: VaultPane,
  parameters: {
    api: {
      "GET /api/vault": POPULATED,
      "POST /api/vault/grants/g-1/revoke": { ...POPULATED, grants: POPULATED.grants.slice(1) },
    },
  },
} satisfies Meta<typeof VaultPane>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Grants open with their time left, and the nodes with their vaults. */
export const Populated: Story = {
  play: async () => {
    const grants = within(await screen.findByRole("list", { name: "Open grants" }));
    await expect(grants.getByText("SoggyHawking")).toBeVisible();
    await expect(grants.getByText("1h 35m left")).toBeVisible();
    await expect(grants.getByText("Under a minute left")).toBeVisible();
    await expect(screen.getByText("No vault")).toBeVisible();
  },
};

/** Revoke asks in a small dialog first; once confirmed the grant leaves the list. */
export const RevokeConfirm: Story = {
  play: async () => {
    await userEvent.click(
      await screen.findByRole("button", { name: "Revoke the 1Password grant on laptop" }),
    );
    const dialog = within(await screen.findByRole("alertdialog"));
    await expect(dialog.getByText(/drops its 1Password session now/u)).toBeVisible();
  },
};

/** Nothing open and no node with a vault: how a grant is asked and approved, and how a node offers a vault. */
export const Empty: Story = {
  parameters: { api: { "GET /api/vault": EMPTY } },
  play: async () => {
    await expect(await screen.findByText(/^No grant is open/u)).toBeVisible();
    await expect(screen.getByText(/is installed and signed in there/u)).toBeVisible();
  },
};

/** Before overlordd answers. */
export const Loading: Story = {
  parameters: { api: { "GET /api/vault": NEVER_ANSWERED } },
};

/** overlordd could not be asked. */
export const ReadFailed: Story = {
  parameters: { api: { "GET /api/vault": { body: { error: "overlordd is down" }, status: 500 } } },
};
