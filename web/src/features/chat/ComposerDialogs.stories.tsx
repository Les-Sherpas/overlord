import type { Builtins } from "@overlord/core/chat/useBuiltins";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { ComposerDialogs } from "./ComposerDialogs";

const SESSION = "Ada";

const CLOSED: Builtins = {
  compact: { ask: null, compacting: false, confirm: fn(), setAsk: fn() },
  model: { open: false, query: "", setOpen: fn(), setQuery: fn() },
  newConversation: {
    confirm: fn(),
    confirming: false,
    request: fn(),
    setConfirming: fn(),
    starting: false,
    ticket: "fix-login",
  },
  resume: { confirm: fn(), open: false, setOpen: fn() },
  run: fn(),
  tree: { open: false, setOpen: fn() },
};

const meta = {
  args: {
    builtins: CLOSED,
    onEditorText: fn(),
    onRewound: fn(),
    project: "/test/workspace",
    session: SESSION,
  },
  component: ComposerDialogs,
  title: "Organisms/Chat/ComposerDialogs",
} satisfies Meta<typeof ComposerDialogs>;

export default meta;
type Story = StoryObj<typeof meta>;

/** `/new` on a session holding a ticket: the yes it waits on. */
export const NewConversation: Story = {
  args: {
    builtins: { ...CLOSED, newConversation: { ...CLOSED.newConversation, confirming: true } },
  },
};

/** `/compact` with instructions: the yes it waits on. */
export const Compact: Story = {
  args: {
    builtins: { ...CLOSED, compact: { ...CLOSED.compact, ask: "Keep the open PR numbers" } },
  },
};

/** `/resume`: the warning before the conversation opens in a terminal while the session is live. */
export const Resume: Story = {
  args: { builtins: { ...CLOSED, resume: { ...CLOSED.resume, open: true } } },
};

/** The dark theme. */
export const NewConversationDark: Story = {
  ...NewConversation,
  globals: { theme: "dark" },
};
