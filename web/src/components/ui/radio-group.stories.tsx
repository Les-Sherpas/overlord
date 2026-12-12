import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";
import { Label } from "@/components/ui/label";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";

const OPTIONS = [
  { label: "Daily", value: "daily" },
  { label: "Weekly", value: "weekly" },
  { label: "Never", value: "never" },
] as const;

const meta = {
  title: "UI/RadioGroup",
  component: RadioGroup,
  args: { "aria-label": "Summary email", defaultValue: "weekly", onValueChange: fn() },
  render: (args) => (
    <RadioGroup {...args}>
      {OPTIONS.map((option) => (
        <Label className="text-sm" key={option.value}>
          <RadioGroupItem value={option.value} />
          {option.label}
        </Label>
      ))}
    </RadioGroup>
  ),
} satisfies Meta<typeof RadioGroup>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One choice out of a few, all visible at once; a click moves the choice. */
export const Default: Story = {
  play: async ({ args, canvas, userEvent }) => {
    const daily = canvas.getByRole("radio", { name: "Daily" });
    await userEvent.click(daily);
    await expect(daily).toBeChecked();
    await expect(canvas.getByRole("radio", { name: "Weekly" })).not.toBeChecked();
    await expect(args.onValueChange).toHaveBeenCalledOnce();
  },
};

/** A choice that cannot change here. */
export const Disabled: Story = { args: { disabled: true } };
