import type { Meta, StoryObj } from "@storybook/react-vite";
import { BrandMark, PRODUCT_NAME } from "@/components/atoms/BrandMark";

const meta = {
  title: "Atoms/BrandMark",
  component: BrandMark,
  args: { size: "md" },
} satisfies Meta<typeof BrandMark>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The product's initial on a primary square, beside its name wherever the product names itself. */
export const Default: Story = {
  render: (args) => (
    <div className="flex items-center gap-2">
      <BrandMark {...args} />
      <span className="font-mono font-semibold">{PRODUCT_NAME}</span>
    </div>
  ),
};

/** The compact mark, for a header line. */
export const Small: Story = { ...Default, args: { size: "sm" } };
