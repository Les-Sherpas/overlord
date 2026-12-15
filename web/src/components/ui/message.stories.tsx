import type { Meta, StoryObj } from "@storybook/react-vite";
import {
  Message,
  MessageAvatar,
  MessageContent,
  MessageFooter,
  MessageGroup,
  MessageHeader,
} from "@/components/ui/message";

const meta = {
  title: "UI/Message",
  component: Message,
  argTypes: { align: { control: "inline-radio", options: ["start", "end"] } },
  parameters: { layout: "padded" },
  render: (args) => (
    <Message {...args}>
      <MessageAvatar>R</MessageAvatar>
      <MessageContent>
        <MessageHeader>Rae · 10:42</MessageHeader>
        <p>The migrations ran clean.</p>
        <MessageFooter>2 tool calls</MessageFooter>
      </MessageContent>
    </Message>
  ),
} satisfies Meta<typeof Message>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A session's reply: who spoke, what they said, what it cost. */
export const Default: Story = {};

/** The reader's own message, mirrored to the end of the row. */
export const Own: Story = {
  args: { align: "end" },
  render: (args) => (
    <Message {...args}>
      <MessageAvatar>L</MessageAvatar>
      <MessageContent>
        <MessageHeader>You · 10:43</MessageHeader>
        <p>Run the tests.</p>
      </MessageContent>
    </Message>
  ),
};

/** A run of turns from one speaker, each with its avatar. */
export const Group: Story = {
  render: () => (
    <MessageGroup className="w-96">
      <Message>
        <MessageAvatar>R</MessageAvatar>
        <MessageContent>
          <MessageHeader>Rae · 10:42</MessageHeader>
          <p>Migrations ran clean.</p>
        </MessageContent>
      </Message>
      <Message>
        <MessageAvatar>R</MessageAvatar>
        <MessageContent>
          <MessageHeader>Rae · 10:43</MessageHeader>
          <p>Tests are next.</p>
        </MessageContent>
      </Message>
    </MessageGroup>
  ),
};
