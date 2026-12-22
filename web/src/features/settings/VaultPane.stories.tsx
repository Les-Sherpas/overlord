import type { VaultView } from "@overlord/api/vault";
import { FixedNow } from "@overlord/core/now";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, screen, within } from "storybook/test";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { VaultPane } from "./VaultPane";

const NOW = Date.parse("2026-12-08T11:00:00Z");
const NOW_S = NOW / 1000;

/** Two Macs that can open a vault (one offline), a Linux box that cannot, and two windows open on the first Mac. */
const POPULATED: VaultView = {
  windows: [
    {
      node: "n-laptop",
      node_name: "laptop",
      opened_by: "SoggyHawking",
      opened_ts: NOW_S - 25 * 60,
      provider: "1password",
      reason: "Rotate the staging database password and update the deploy secret",
      until_ts: NOW_S + 95 * 60,
      via: "biometric",
    },
    {
      node: "n-laptop",
      node_name: "laptop",
      opened_by: null,
      opened_ts: NOW_S - 5 * 3600,
      provider: "bitwarden",
      reason: null,
      until_ts: NOW_S + 40,
      via: "ssh",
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
  writes: [
    {
      error: null,
      fields: ["client_id", "client_secret"],
      node: "mac-vault",
      outcome: "ok",
      provider: "1password",
      session: "SoggyHawking",
      tickets: ["vault-write-tool"],
      title: "Qonto API",
      ts: NOW_S - 300,
      vault: "Loup",
    },
    {
      error: "denied: Touch ID was cancelled on the Mac",
      fields: ["api_key"],
      node: null,
      outcome: "refused",
      provider: "1password",
      session: "QuietTesla",
      tickets: [],
      title: "Stripe live key",
      ts: NOW_S - 3600,
      vault: "Loup",
    },
  ],
};

/** One Linux node, no vault anywhere, nothing open, nothing created. */
const EMPTY: VaultView = {
  windows: [],
  writes: [],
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
  decorators: [
    (Story) => (
      <FixedNow value={NOW}>
        <Story />
      </FixedNow>
    ),
  ],
  parameters: {
    api: {
      "GET /api/vault": POPULATED,
    },
  },
} satisfies Meta<typeof VaultPane>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Windows open with their time left, and the nodes with their vaults. */
export const Populated: Story = {
  play: async () => {
    const windows = within(await screen.findByRole("list", { name: "Open windows" }));
    await expect(windows.getByText("SoggyHawking")).toBeVisible();
    await expect(windows.getByText("1h 35m left")).toBeVisible();
    await expect(windows.getByText("Under a minute left")).toBeVisible();
    await expect(screen.getByText("No vault")).toBeVisible();
  },
};

/** Nothing open and no node with a vault: how a window is opened, and how a node offers a vault. */
export const Empty: Story = {
  parameters: { api: { "GET /api/vault": EMPTY } },
  play: async () => {
    await expect(await screen.findByText(/^No window is open/u)).toBeVisible();
    await expect(screen.getByText(/vault setup/u)).toBeVisible();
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
