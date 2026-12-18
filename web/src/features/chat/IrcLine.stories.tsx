import { IrcNamesContext } from "@overlord/core/chat/ircNames";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor } from "storybook/test";
import { When } from "@/components/atoms/When";
import { NOW } from "../../../.storybook/app";
import { withReading } from "../../../.storybook/frame";
import { IrcLine } from "./IrcLine";

const LONG =
  "QUESTION: [privileged-access] the vault tool needs a second reviewer before it can read the deploy keys; should I ask RubberyElion to assign one, or wait for the user's call on D4?";

const meta = {
  args: { peer: "FlimsyCarson", text: LONG, time: <When at={NOW} /> },
  component: IrcLine,
  decorators: [
    withReading("narrow"),
    (Story) => (
      <IrcNamesContext.Provider value={{ pids: new Map(), self: "Ann" }}>
        <Story />
      </IrcNamesContext.Provider>
    ),
  ],
  title: "Molecules/Chat/IrcLine",
} satisfies Meta<typeof IrcLine>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A message in from another session: `peer → Ann:` and its excerpt; opened, the words in full. */
export const Incoming: Story = {
  play: async ({ canvas }) => {
    const line = canvas.getByRole("button");
    await expect(line).toHaveAttribute("aria-expanded", "false");
    await userEvent.click(line);
    await expect(line).toHaveAttribute("aria-expanded", "true");
    await waitFor(() => expect(canvas.getAllByText(LONG).at(-1)).toBeVisible());
  },
};

/** One the session sent: `Ann → peer:`. */
export const Outgoing: Story = {
  args: {
    outgoing: true,
    peer: "Lead",
    text: "Gate is red on one test; rebasing again before I push.",
  },
};

/** The dark theme. */
export const IncomingDark: Story = { globals: { theme: "dark" } };
