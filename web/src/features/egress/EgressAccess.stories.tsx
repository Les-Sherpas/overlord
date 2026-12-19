import { type EgressAccess as Access, egressAccessQuery } from "@overlord/api/egress/query";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { expect } from "storybook/test";
import { EgressAccess } from "./EgressAccess";

const PROJECT = "/story/workspace";
const OWNER = "lens:weather";

const ACCESS: Access = {
  hosts: [
    {
      bytes: 2048,
      calls: 14,
      host: "api.openweathermap.org",
      last: new Date(Date.now() - 5 * 60_000).toISOString(),
      last_status: 200,
      revoked: false,
    },
    {
      bytes: 0,
      calls: 1,
      host: "tracker.example.com",
      last: new Date(Date.now() - 3 * 3_600_000).toISOString(),
      last_status: null,
      revoked: true,
    },
  ],
  secrets: [
    {
      approval: null,
      decided: null,
      host: "api.openweathermap.org",
      placement: "query appid",
      ref: "op://Private/OpenWeather/credential",
      state: "granted",
    },
    {
      approval: 12,
      decided: null,
      host: "api.github.com",
      placement: "header Authorization",
      ref: "secret:work/GITHUB",
      state: "pending",
    },
  ],
};

function seeded(access: Access) {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
  client.setQueryData(egressAccessQuery(PROJECT, OWNER).queryKey, access);
  return client;
}

const meta = {
  component: EgressAccess,
  args: { owner: OWNER, project: PROJECT },
  title: "Molecules/Egress/EgressAccess",
} satisfies Meta<typeof EgressAccess>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Folded under a lens: one quiet line, which says when a secret waits for the user's answer. */
export const Default: Story = {
  decorators: [
    (Story) => (
      <QueryClientProvider client={seeded(ACCESS)}>
        <div className="w-96">
          <Story />
        </div>
      </QueryClientProvider>
    ),
  ],
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: /Network/u }));
    await expect(
      await canvas.findByRole("button", { name: "Revoke api.openweathermap.org" }),
    ).toBeVisible();
  },
};

/** A lens that never fetched shows nothing. */
export const Empty: Story = {
  decorators: [
    (Story) => (
      <QueryClientProvider client={seeded({ hosts: [], secrets: [] })}>
        <Story />
      </QueryClientProvider>
    ),
  ],
  play: async ({ canvas }) => {
    await expect(canvas.queryByRole("button", { name: /Network/u })).toBeNull();
  },
};
