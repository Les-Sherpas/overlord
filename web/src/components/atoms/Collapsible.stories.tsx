import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/atoms/Collapsible";

const meta = {
  title: "Atoms/Collapsible",
  component: Collapsible,
  render: (args) => (
    <Collapsible {...args} className="flex w-72 flex-col">
      <CollapsibleTrigger render={<Button size="dense" variant="ghost" />}>
        Show 2 hidden steps
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex flex-col gap-1 pt-2 text-sm">
          <span>Install dependencies</span>
          <span>Run migrations</span>
        </div>
      </CollapsibleContent>
    </Collapsible>
  ),
} satisfies Meta<typeof Collapsible>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Detail most readers skip, one click away; a click grows it open. */
export const Default: Story = {
  play: async ({ canvas, userEvent }) => {
    const trigger = canvas.getByRole("button", { name: "Show 2 hidden steps" });
    await expect(canvas.queryByText("Run migrations")).toBeNull();
    await expect(trigger).toHaveAttribute("aria-expanded", "false");
    await userEvent.click(trigger);
    await expect(trigger).toHaveAttribute("aria-expanded", "true");
    // It grows from nothing and fades in: visible once the fold has run.
    await waitFor(async () => expect(await canvas.findByText("Run migrations")).toBeVisible());
  },
};

/** The same detail shown from the start. */
export const Open: Story = { args: { defaultOpen: true } };

/** Open, a click folds it away: the panel shrinks and fades, then leaves the page. */
export const Closing: Story = {
  args: { defaultOpen: true },
  play: async ({ canvas, userEvent }) => {
    const trigger = canvas.getByRole("button", { name: "Show 2 hidden steps" });
    await expect(canvas.getByText("Run migrations")).toBeVisible();
    await userEvent.click(trigger);
    await expect(trigger).toHaveAttribute("aria-expanded", "false");
    await waitFor(() => expect(canvas.queryByText("Run migrations")).toBeNull());
  },
};

/** Folded but findable: the rows stay in the page, hidden until the browser's find reaches them, which opens it. */
export const Findable: Story = {
  render: (args) => (
    <Collapsible {...args} className="flex w-72 flex-col">
      <CollapsibleTrigger render={<Button size="dense" variant="ghost" />}>
        Show 2 hidden steps
      </CollapsibleTrigger>
      <CollapsibleContent hiddenUntilFound={true}>
        <div className="flex flex-col gap-1 pt-2 text-sm">
          <span>Install dependencies</span>
          <span>Run migrations</span>
        </div>
      </CollapsibleContent>
    </Collapsible>
  ),
  play: async ({ canvas }) => {
    const row = canvas.getByText("Run migrations");
    await expect(row).not.toBeVisible();
    await expect(row.closest("[hidden]")).toHaveAttribute("hidden", "until-found");
  },
};
