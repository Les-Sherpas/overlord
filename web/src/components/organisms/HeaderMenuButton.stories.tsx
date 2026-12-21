import type { Meta, StoryObj } from "@storybook/react-vite";
import { MessageCircleQuestionIcon, OctagonAlertIcon } from "lucide-react";
import { type ComponentProps, useState } from "react";
import { expect, fn, screen, userEvent, waitFor, within } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { HeaderMenuButton } from "./HeaderMenuButton";

const ENTRIES = [
  "fix-login waits on port-the-queue",
  "docs-sweep is parked until Monday",
  "worker-3 broke: no model answers",
];

/** What a header list holds: one row per entry, each with the button that clears it. */
function Entries({ count }: { readonly count: number }) {
  return (
    <ul className="flex flex-col">
      {ENTRIES.slice(0, count).map((entry) => (
        <li
          className="flex items-center justify-between gap-2 border-b border-border-faint px-3 py-2.5 last:border-b-0"
          key={entry}
        >
          <span className="min-w-0 truncate">{entry}</span>
          <Button size="dense" variant="outline">
            Clear
          </Button>
        </li>
      ))}
    </ul>
  );
}

/** The button with its open state held, as `BlockersButton` and `QuestionsButton` hold it. */
function Held(props: ComponentProps<typeof HeaderMenuButton>) {
  const [open, setOpen] = useState(props.open);
  return (
    <HeaderMenuButton
      {...props}
      onOpenChange={(next) => {
        setOpen(next);
        props.onOpenChange(next);
      }}
      open={open}
    />
  );
}

const meta = {
  title: "Organisms/HeaderMenuButton",
  component: HeaderMenuButton,
  args: {
    children: <Entries count={3} />,
    count: 3,
    icon: <OctagonAlertIcon aria-hidden="true" />,
    label: "3 blockers",
    onOpenChange: fn(),
    open: false,
    title: "Blockers",
    tone: "danger",
  },
  argTypes: { children: { control: false }, icon: { control: false } },
  decorators: [
    (Story) => (
      <div className="flex justify-end p-4">
        <Story />
      </div>
    ),
  ],
  parameters: { docs: { story: { height: "28rem", inline: false } } },
  render: (args) => <Held {...args} />,
} satisfies Meta<typeof HeaderMenuButton>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Closed, in the danger tone: something is broken. */
export const Closed: Story = {};

/** The warn tone: a refusing rule or a question waiting past a day. */
export const Warn: Story = { args: { tone: "warn" } };

/** The info tone: only waits, nothing the user must fix. */
export const Info: Story = {
  args: {
    children: <Entries count={1} />,
    count: 1,
    icon: <MessageCircleQuestionIcon aria-hidden="true" />,
    label: "1 question",
    title: "Questions",
    tone: "info",
  },
};

/** No count: nothing waits, and the caller hides the button (`hidden`), which draws nothing. */
export const Empty: Story = { args: { children: <Entries count={0} />, count: 0, hidden: true } };

/** Open at the desk: a dropdown under the button, its own scroll under a height cap. */
export const OpenAtTheDesk: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "3 blockers" }));
    await waitFor(() => expect(screen.getByRole("dialog", { name: "Blockers" })).toBeVisible());
  },
};

/** The same in the dark. */
export const OpenAtTheDeskDark: Story = { ...OpenAtTheDesk, globals: { theme: "dark" } };

/** Open on a phone: a sheet from the bottom edge, its title as its heading. */
export const OpenOnAPhone: Story = {
  ...OpenAtTheDesk,
  globals: { viewport: { value: "mobile1" } },
};
