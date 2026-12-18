import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { ConnectClaudeAccount } from "./ConnectClaudeAccount";

const meta = {
  title: "Organisms/Usage/ConnectClaudeAccount",
  component: ConnectClaudeAccount,
  args: { project: "/test/workspace" },
  decorators: [(Story) => <div className="w-[min(40rem,95vw)]">{Story()}</div>],
  parameters: {
    api: {
      "POST /api/mimic/accounts/sign-in": { url: "https://claude.example/oauth/authorize" },
    },
  },
} satisfies Meta<typeof ConnectClaudeAccount>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A hub with no account: the card that signs one in. */
export const Default: Story = {};

/** The sign-in page opened: paste its code. */
export const Code: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(canvas.getAllByRole("button")[0] as HTMLElement);
    await expect(await canvas.findByRole("textbox")).toBeTruthy();
  },
};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
