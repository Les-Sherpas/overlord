import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, waitFor, within } from "storybook/test";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
} from "@/components/atoms/Select";

const THEMES = [
  { label: "Light", value: "light" },
  { label: "Dark", value: "dark" },
  { label: "System", value: "system" },
];

const meta = {
  title: "Atoms/Select",
  component: Select,
  args: { defaultValue: "system", items: THEMES, onValueChange: fn() },
  render: (args) => (
    <Select {...args}>
      <SelectTrigger aria-label="Theme" className="w-40">
        <SelectValue />
      </SelectTrigger>
      <SelectContent aria-label="Theme">
        <SelectGroup>
          <SelectLabel>Theme</SelectLabel>
          {THEMES.map((theme) => (
            <SelectItem key={theme.value} value={theme.value}>
              {theme.label}
            </SelectItem>
          ))}
        </SelectGroup>
      </SelectContent>
    </Select>
  ),
} satisfies Meta<typeof Select>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One value out of a short fixed list that need not stay visible; picking closes the list. */
export const Default: Story = {
  play: async ({ args, canvas, canvasElement, userEvent }) => {
    const trigger = canvas.getByRole("combobox", { name: "Theme" });
    await userEvent.click(trigger);
    const body = within(canvasElement.ownerDocument.body);
    const option = await body.findByRole("option", { name: "Dark" });
    // The list enters with an animation: a click before it settles lands on a pointer-events-none popup.
    await waitFor(() => expect(option).toBeVisible());
    await userEvent.click(option);
    await waitFor(() => expect(trigger).toHaveTextContent("Dark"));
    await expect(args.onValueChange).toHaveBeenCalledOnce();
    // The open popup marks the page outside it `aria-hidden` (base-ui modality); closing runs axe on the
    // resting state, where nothing focusable is hidden.
    await userEvent.keyboard("{Escape}");
  },
};

/** A choice that cannot change here. */
export const Disabled: Story = { args: { disabled: true } };

/** A small trigger for a dense toolbar. */
export const Small: Story = {
  render: (args) => (
    <Select {...args}>
      <SelectTrigger aria-label="Theme" className="w-32" size="sm">
        <SelectValue />
      </SelectTrigger>
      <SelectContent aria-label="Theme">
        {THEMES.map((theme) => (
          <SelectItem key={theme.value} value={theme.value}>
            {theme.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  ),
};

/** Options in labelled groups split by a rule. */
export const Grouped: Story = {
  args: {
    defaultValue: "sonnet",
    items: [
      { label: "Sonnet", value: "sonnet" },
      { label: "Opus", value: "opus" },
      { label: "GPT", value: "gpt" },
    ],
  },
  render: (args) => (
    <Select {...args}>
      <SelectTrigger aria-label="Model" className="w-44">
        <SelectValue />
      </SelectTrigger>
      <SelectContent aria-label="Theme">
        <SelectGroup>
          <SelectLabel>Anthropic</SelectLabel>
          <SelectItem value="sonnet">Sonnet</SelectItem>
          <SelectItem value="opus">Opus</SelectItem>
        </SelectGroup>
        <SelectSeparator />
        <SelectGroup>
          <SelectLabel>OpenAI</SelectLabel>
          <SelectItem value="gpt">GPT</SelectItem>
        </SelectGroup>
      </SelectContent>
    </Select>
  ),
};
