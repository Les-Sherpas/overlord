import type { Meta, StoryObj } from "@storybook/react-vite";
import { createPopoverHandle } from "@/components/atoms/Popover";
import { withDock } from "../../../.storybook/dock";
import { ChatNotices, ChatTitle, TerminalButton } from "./ChatHead";

const meta = {
  args: {
    main: false,
    phone: false,
    session: "worker-fix-login-redirect",
    task: { id: "H", title: "Review the login redirect fix" },
    whyHandle: createPopoverHandle<unknown>(),
    words: {},
  },
  component: ChatTitle,
  decorators: [
    (Story) => (
      <h1 className="flex w-60 min-w-0 items-center text-base font-semibold">
        <Story />
      </h1>
    ),
  ],
  title: "Molecules/Chat/ChatHead",
} satisfies Meta<typeof ChatTitle>;

export default meta;
type Story = StoryObj<typeof meta>;

/** At the desk: the session's name. */
export const Title: Story = {};

/** On a phone, on a task: the name on up to two lines, the task under it, the block one tap that explains the state. */
export const TitleOnAPhone: Story = { args: { phone: true } };

/** On a phone, the main session: the vocabulary's word for it. */
export const MainOnAPhone: Story = { args: { main: true, phone: true } };

/** The head's notices off a phone: the queue's count and a lost stream. */
export const Notices: Story = {
  render: () => <ChatNotices notLive={true} queued={2} />,
};

/** The head's Terminal, in its edge group. */
export const Terminal: Story = {
  decorators: [withDock],
  render: () => <TerminalButton project="/test/workspace" session="Ann" />,
};

/** The dark theme. */
export const TitleOnAPhoneDark: Story = { args: { phone: true }, globals: { theme: "dark" } };
