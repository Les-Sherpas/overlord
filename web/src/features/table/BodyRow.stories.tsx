import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { BodyRow } from "./BodyRow";
import { type StoryRow, StoryTable } from "./storyTable";

/** A row needs its table's live model: every story draws it in the table `useDataTable` builds. */
const meta = {
  component: BodyRow<StoryRow>,
  parameters: { layout: "fullscreen" },
  render: () => <StoryTable name="story-rows" />,
  title: "Molecules/Table/BodyRow",
} satisfies Meta;

export default meta;
/** The table builds the props: no story passes args. */
type Story = StoryObj;

/** Each row's title is its link; the asides sit to the right. */
export const Default: Story = {};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** Checkable rows: two checked raise the selection bar. */
export const Selected: Story = {
  render: () => <StoryTable name="story-rows-select" selectable={true} />,
  play: async ({ canvasElement }) => {
    const boxes = within(canvasElement).getAllByRole("checkbox");
    await userEvent.click(boxes[1] as HTMLElement);
    await userEvent.click(boxes[2] as HTMLElement);
    await expect(
      await within(document.body).findByRole("button", { name: "Close 2" }),
    ).toBeTruthy();
  },
};

/** On a phone: the asides fold under the title. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

/** No row yet: the table's empty state. */
export const Empty: Story = { render: () => <StoryTable name="story-rows-empty" rows={[]} /> };
