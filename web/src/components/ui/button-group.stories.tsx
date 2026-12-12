import type { Meta, StoryObj } from "@storybook/react-vite";
import { ChevronDownIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ButtonGroup, ButtonGroupSeparator, ButtonGroupText } from "@/components/ui/button-group";
import { Input } from "@/components/ui/input";

const meta = {
  title: "UI/ButtonGroup",
  component: ButtonGroup,
  argTypes: { orientation: { control: "inline-radio", options: ["horizontal", "vertical"] } },
  render: (args) => (
    <ButtonGroup {...args}>
      <Button variant="outline">Day</Button>
      <Button variant="outline">Week</Button>
      <Button variant="outline">Month</Button>
    </ButtonGroup>
  ),
} satisfies Meta<typeof ButtonGroup>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Related actions joined into one control. */
export const Default: Story = {};

/** The same, stacked. */
export const Vertical: Story = { args: { orientation: "vertical" } };

/** A split button: the main action and a menu of variants, split by a rule. */
export const Split: Story = {
  render: (args) => (
    <ButtonGroup {...args}>
      <Button>Merge</Button>
      <ButtonGroupSeparator />
      <Button aria-label="More merge options" size="icon">
        <ChevronDownIcon />
      </Button>
    </ButtonGroup>
  ),
};

/** An input with a fixed prefix and its submit action. */
export const WithInput: Story = {
  render: (args) => (
    <ButtonGroup {...args}>
      <ButtonGroupText>https://</ButtonGroupText>
      <Input aria-label="Address" placeholder="example.com" />
      <Button variant="outline">Open</Button>
    </ButtonGroup>
  ),
};
