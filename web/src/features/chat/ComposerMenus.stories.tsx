import type { Builtins } from "@overlord/core/chat/useBuiltins";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, screen } from "storybook/test";
import { withDock } from "../../../.storybook/dock";
import { AttachMenu, ChatViewItems, MoreMenu } from "./ComposerMenus";

const BUILTINS: Builtins = {
  compact: { ask: null, compacting: false, confirm: fn(), setAsk: fn() },
  model: { open: false, query: "", setOpen: fn(), setQuery: fn() },
  newConversation: {
    confirm: fn(),
    confirming: false,
    request: fn(),
    setConfirming: fn(),
    starting: false,
    ticket: null,
  },
  resume: { confirm: fn(), open: false, setOpen: fn() },
  run: fn(),
  tree: { open: false, setOpen: fn() },
};

const VIEW = (
  <ChatViewItems
    details={false}
    onDetails={fn()}
    project="/test/workspace"
    session="Lead"
    terminal={true}
  />
);

const meta = {
  args: { builtins: BUILTINS, live: true, stopped: false, view: VIEW },
  component: MoreMenu,
  decorators: [
    withDock,
    (Story) => (
      <div className="flex h-96 w-96 items-end">
        <Story />
      </div>
    ),
  ],
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button"));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
  title: "Molecules/Chat/ComposerMenus",
} satisfies Meta<typeof MoreMenu>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The "…" door open: this chat's view (Details, the Navigator, a terminal, the system prompt), then the conversation. */
export const More: Story = {};

/** The session does not answer: its actions greyed, the view still works. */
export const NotLive: Story = { args: { live: false } };

/** A stopped session: the view alone. */
export const Stopped: Story = { args: { stopped: true } };

/** The paperclip's menu: an image, a file or video, a folder. */
export const Attach: Story = { render: () => <AttachMenu disabled={false} onPick={fn()} /> };

/** The dark theme. */
export const MoreDark: Story = { globals: { theme: "dark" } };
