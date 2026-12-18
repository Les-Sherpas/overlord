import type { Meta, StoryObj } from "@storybook/react-vite";
import { ArrowUpIcon, SearchIcon, XIcon } from "lucide-react";
import { expect } from "storybook/test";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupButton,
  InputGroupInput,
  InputGroupText,
  InputGroupTextarea,
} from "@/components/molecules/InputGroup";

const meta = {
  title: "Molecules/InputGroup",
  component: InputGroup,
  args: { className: "w-80" },
} satisfies Meta<typeof InputGroup>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A search field: the icon says what the input is for. */
export const Default: Story = {
  render: (args) => (
    <InputGroup {...args}>
      <InputGroupAddon>
        <SearchIcon />
      </InputGroupAddon>
      <InputGroupInput aria-label="Search" placeholder="Search" />
    </InputGroup>
  ),
};

/** A fixed unit after the value. */
export const WithText: Story = {
  render: (args) => (
    <InputGroup {...args}>
      <InputGroupInput aria-label="Timeout" defaultValue="30" inputMode="numeric" />
      <InputGroupAddon align="inline-end">
        <InputGroupText>seconds</InputGroupText>
      </InputGroupAddon>
    </InputGroup>
  ),
};

/** An inline action on the value, such as clearing it; `type` stays "button" so a form is not submitted. */
export const WithButton: Story = {
  render: (args) => (
    <InputGroup {...args}>
      <InputGroupInput aria-label="Filter" defaultValue="failing" />
      <InputGroupAddon align="inline-end">
        <InputGroupButton aria-label="Clear the filter" size="icon-xs">
          <XIcon />
        </InputGroupButton>
      </InputGroupAddon>
    </InputGroup>
  ),
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("button", { name: "Clear the filter" })).toHaveAttribute(
      "type",
      "button",
    );
  },
};

/** A composer: multi-line text with its send action under it. */
export const Composer: Story = {
  render: (args) => (
    <InputGroup {...args}>
      <InputGroupTextarea aria-label="Message" placeholder="Ask anything" />
      <InputGroupAddon align="block-end">
        <InputGroupButton aria-label="Send" className="ml-auto" size="icon-sm" variant="default">
          <ArrowUpIcon />
        </InputGroupButton>
      </InputGroupAddon>
    </InputGroup>
  ),
};
