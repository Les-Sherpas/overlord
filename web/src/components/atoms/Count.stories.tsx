import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Count } from "@/components/atoms/Count";

const meta = {
  title: "Atoms/Count",
  component: Count,
  args: { value: 3 },
} satisfies Meta<typeof Count>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A discrete count at rest; a first draw never animates. */
export const Default: Story = {};

function Stepper() {
  const [value, setValue] = useState(9);
  return (
    <div className="flex items-center gap-3">
      <Button onClick={() => setValue((v) => Math.max(0, v - 1))} size="dense" variant="outline">
        −
      </Button>
      <Count className="text-lg" value={value} />
      <Button onClick={() => setValue((v) => v + 1)} size="dense" variant="outline">
        +
      </Button>
    </div>
  );
}

/** Digits roll up as the count grows and down as it shrinks; for reduced motion they fade in place. */
export const Stepping: Story = { render: () => <Stepper /> };
