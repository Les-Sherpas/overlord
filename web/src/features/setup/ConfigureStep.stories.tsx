import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { ConfigureStep } from "./ConfigureStep";

const meta = {
  title: "Molecules/Setup/ConfigureStep",
  component: ConfigureStep,
  args: { outcome: null, project: "/perso/garden" },
  decorators: [(Story) => <div className="flex h-96 w-[min(40rem,95vw)]">{Story()}</div>],
  parameters: { api: { "GET /api/snapshot": snapshotOf(fixture) } },
} satisfies Meta<typeof ConfigureStep>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The workspace exists: on to it, or to its settings. */
export const Ready: Story = {};

/** A create that stopped partway: what the workspace has so far, the server's words folded. */
export const Partway: Story = {
  args: { outcome: { error: "overlordd answered 500: the main session did not start in 30 s" } },
};

/** The same in the dark. */
export const Dark: Story = { ...Partway, globals: { theme: "dark" } };
