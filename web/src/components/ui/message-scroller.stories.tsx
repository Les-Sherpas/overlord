import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor } from "storybook/test";
import {
  MessageScroller,
  MessageScrollerButton,
  MessageScrollerContent,
  MessageScrollerItem,
  MessageScrollerProvider,
  MessageScrollerViewport,
} from "@/components/ui/message-scroller";

interface Props {
  autoScroll?: boolean;
  defaultScrollPosition?: "start" | "end" | "last-anchor";
  lines?: number;
}

const LINES = 30;

/**
 * A tall list in a short box: `defaultScrollPosition` opens it at the end, so a reader arriving late sees the
 * newest message.
 */
function ScrollerDemo({ autoScroll = true, defaultScrollPosition = "end", lines = LINES }: Props) {
  return (
    <MessageScrollerProvider autoScroll={autoScroll} defaultScrollPosition={defaultScrollPosition}>
      <MessageScroller className="relative h-64 w-80 rounded-md border">
        <MessageScrollerViewport data-testid="viewport">
          <MessageScrollerContent className="p-3 text-sm">
            {Array.from({ length: lines }, (_, i) => (
              <MessageScrollerItem key={i} messageId={String(i + 1)}>
                Message {i + 1}
              </MessageScrollerItem>
            ))}
          </MessageScrollerContent>
        </MessageScrollerViewport>
        <MessageScrollerButton />
      </MessageScroller>
    </MessageScrollerProvider>
  );
}

function viewportScrolled(canvasElement: HTMLElement): boolean {
  const viewport = canvasElement.querySelector("[data-testid=viewport]");
  return viewport instanceof HTMLElement && viewport.scrollTop > 0;
}

const meta = {
  title: "UI/MessageScroller",
  component: MessageScroller,
  parameters: { layout: "fullscreen" },
  render: () => <ScrollerDemo />,
} satisfies Meta<typeof MessageScroller>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A transcript that opens on its newest message, following new ones as they arrive. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(viewportScrolled(canvasElement)).toBe(true));
  },
};

/** Read from the top, for a conversation short enough to read in order. */
export const Start: Story = {
  render: () => <ScrollerDemo defaultScrollPosition="start" />,
  play: async ({ canvasElement }) => {
    await expect(viewportScrolled(canvasElement)).toBe(false);
  },
};

/** A few messages that fit: nothing scrolls, and the jump button stays inert. */
export const Fits: Story = {
  render: () => <ScrollerDemo lines={1} />,
  play: async ({ canvasElement }) => {
    await expect(viewportScrolled(canvasElement)).toBe(false);
  },
};
