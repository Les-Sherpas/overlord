import { zTodos } from "@overlord/api/client/zod.gen";
import many from "@overlord/api/testing/fixtures/todos-150.json";
import { todosPage } from "@overlord/api/testing/todos";
import { NO_VOCAB } from "@overlord/api/vocab";
import { INBOX_VIEW, NEEDS_REPLY_VIEW } from "@overlord/core/inbox/view";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ComponentProps, useState } from "react";
import { expect, fn, screen, userEvent, within } from "storybook/test";
import { InboxFilters } from "./InboxFilters";

const COUNTS = todosPage(zTodos.parse(many), { band: "needs,hand,later" }).counts;

/** The filters with the view held in state, as the page holds it from the route. */
function Held(props: ComponentProps<typeof InboxFilters>) {
  const [view, setView] = useState(props.view);
  return (
    <InboxFilters
      {...props}
      onView={(next) => {
        setView(next);
        props.onView(next);
      }}
      view={view}
    />
  );
}

const meta = {
  args: {
    counts: COUNTS,
    defaults: INBOX_VIEW.filters,
    onView: fn(),
    view: INBOX_VIEW,
    vocab: NO_VOCAB,
  },
  component: InboxFilters,
  decorators: [
    (Story) => (
      <div className="w-full max-w-4xl p-4">
        <Story />
      </div>
    ),
  ],
  parameters: { layout: "fullscreen" },
  render: (args) => <Held {...args} />,
  title: "Organisms/Inbox/InboxFilters",
} satisfies Meta<typeof InboxFilters>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The default view: Attention and Priority up front, the rest in More filters, each value counted. */
export const Default: Story = {};

/** The same in the dark. */
export const DefaultDark: Story = { globals: { theme: "dark" } };

/** Needs reply on: the chip tinted. */
export const NeedsReply: Story = { args: { view: NEEDS_REPLY_VIEW } };

/** More filters open: State, Age, Committed and Source. */
export const MoreOpen: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /More filters/u }));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
};

/** Before the counts arrive: the filters without their numbers. */
export const Counting: Story = { args: { counts: undefined } };

/** On a phone: the chips scroll sideways. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
