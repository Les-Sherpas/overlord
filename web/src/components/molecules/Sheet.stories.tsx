import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor, within } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { Checkbox } from "@/components/atoms/Checkbox";
import { Label } from "@/components/atoms/Label";
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetDescription,
  SheetFooter,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from "@/components/molecules/Sheet";

function FiltersSheet({ side }: { side: "top" | "right" | "bottom" | "left" }) {
  return (
    <Sheet>
      <SheetTrigger render={<Button variant="outline" />}>Filters</SheetTrigger>
      <SheetContent side={side}>
        <SheetHeader>
          <SheetTitle>Filters</SheetTitle>
          <SheetDescription>Narrow the list.</SheetDescription>
        </SheetHeader>
        <div className="px-4">
          <Label className="text-sm">
            <Checkbox defaultChecked={true} />
            Only failing
          </Label>
        </div>
        <SheetFooter>
          <SheetClose render={<Button />}>Apply</SheetClose>
        </SheetFooter>
      </SheetContent>
    </Sheet>
  );
}

const meta = {
  title: "Molecules/Sheet",
  component: Sheet,
} satisfies Meta<typeof Sheet>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Secondary content from the edge of the screen, the page still in view behind it. */
export const Right: Story = {
  render: () => <FiltersSheet side="right" />,
  play: async ({ canvas, canvasElement, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Filters" }));
    const body = within(canvasElement.ownerDocument.body);
    const sheet = await body.findByRole("dialog", { name: "Filters" });
    // The sheet enters with an animation: a click before it settles lands on a pointer-events-none overlay.
    await waitFor(() => expect(sheet).toBeVisible());
    await userEvent.click(within(sheet).getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(body.queryByRole("dialog")).toBeNull());
  },
};

/** From the left, where navigation lives. */
export const Left: Story = { render: () => <FiltersSheet side="left" /> };

/** From the bottom, the thumb's reach on a phone. */
export const Bottom: Story = { render: () => <FiltersSheet side="bottom" /> };
