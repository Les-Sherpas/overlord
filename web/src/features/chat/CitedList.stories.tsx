import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { withReading } from "../../../.storybook/frame";
import { CitedList } from "./CitedList";

const AT = Date.parse("2026-11-27T06:12:00.000Z");

const meta = {
  args: {
    cited: [
      {
        excerpt: "The guard read the session before the cookie parser ran.",
        id: "c1",
        source: { at: AT, author: "Ann", key: "assistant:1" },
      },
      {
        comment: "Check logout for the same thing.",
        excerpt: "Logout clears the cookie after the guard too.",
        id: "c2",
        source: { at: AT + 60_000, author: "Ann", key: "assistant:2" },
      },
    ],
    setCited: fn(),
  },
  component: CitedList,
  decorators: [withReading("wide")],
  title: "Molecules/Chat/CitedList",
} satisfies Meta<typeof CitedList>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The excerpts the next message cites, one with a comment, each to take back out. */
export const TwoCited: Story = {};

/** Nothing cited: nothing drawn. */
export const None: Story = { args: { cited: [] } };

/** The dark theme. */
export const TwoCitedDark: Story = { globals: { theme: "dark" } };
