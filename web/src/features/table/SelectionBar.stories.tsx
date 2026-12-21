import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { SelectionBar } from "./SelectionBar";

const STATE = {
  all: 40,
  chosen: 3,
  clear: fn(),
  everything: false,
  more: false,
  noun: (n: number) => (n === 1 ? "todo" : "todos"),
  pickAll: fn(),
  selectAll: null,
  toggleEverything: fn(),
};

const meta = {
  args: {
    actions: (
      <Button size="dense" variant="outline">
        Close
      </Button>
    ),
    measure: () => undefined,
    state: STATE,
  },
  component: SelectionBar,
  decorators: [(Story) => <div className="relative h-48">{Story()}</div>],
  title: "Molecules/Table/SelectionBar",
} satisfies Meta<typeof SelectionBar>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Three rows checked, with the page's action and Clear. */
export const Chosen: Story = {};

/** The view matches more than the page: offer every one. */
export const MoreThanThePage: Story = { args: { state: { ...STATE, more: true } } };

/** Every row the view matches is chosen. */
export const Everything: Story = { args: { state: { ...STATE, everything: true, more: true } } };

/** On a phone: Select all while not every row on screen is checked. */
export const OnAPhone: Story = {
  args: { state: { ...STATE, selectAll: 20 } },
  globals: { viewport: { value: "mobile1" } },
};

/** Nothing checked: nothing drawn. */
export const None: Story = { args: { state: null } };
