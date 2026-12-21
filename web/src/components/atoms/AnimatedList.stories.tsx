import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, waitFor } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { AnimatedItem, AnimatedList, useListMotion } from "./AnimatedList";

const NAMES = ["Renew the domain", "Buy the mattress", "Call the dentist", "Send the invoice"];

function Demo() {
  const motion = useListMotion();
  const [gone, setGone] = useState<readonly string[]>([]);
  const shown = NAMES.filter((n) => !gone.includes(n));
  return (
    <div className="flex w-80 flex-col gap-2">
      <AnimatedList
        aria-label="Todos"
        as="ul"
        className="flex flex-col divide-y rounded-lg border bg-card"
        motion={motion}
      >
        {shown.map((name) => (
          <AnimatedItem
            as="li"
            className="flex items-center gap-2 px-3 py-2"
            itemKey={name}
            key={name}
          >
            <span className="flex-1 text-sm">{name}</span>
            <Button
              aria-label={`Done: ${name}`}
              onClick={() => {
                motion.leave(name);
                setGone((g) => [...g, name]);
              }}
              size="inline"
              variant="outline"
            >
              Done
            </Button>
          </AnimatedItem>
        ))}
      </AnimatedList>
      <Button
        disabled={gone.length === 0}
        onClick={() => {
          const back = gone.at(-1);
          if (back !== undefined) {
            motion.restore(back);
            setGone((g) => g.slice(0, -1));
          }
        }}
        size="dense"
        variant="ghost"
      >
        Undo
      </Button>
    </div>
  );
}

const meta = {
  title: "Atoms/AnimatedList",
  component: AnimatedList,
  args: { as: "ul" },
  render: () => <Demo />,
} satisfies Meta<typeof AnimatedList<"ul">>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A row that is done fades out and the rows below close up; Undo opens the gap and the row returns tinted. */
export const Default: Story = {
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Done: Buy the mattress" }));
    await waitFor(() => expect(canvas.queryByText("Buy the mattress")).toBeNull());
    await expect(canvas.getAllByRole("listitem")).toHaveLength(3);
    await userEvent.click(canvas.getByRole("button", { name: "Undo" }));
    // It fades back in over the house duration: visible once that has run.
    await waitFor(async () => expect(await canvas.findByText("Buy the mattress")).toBeVisible());
  },
};
