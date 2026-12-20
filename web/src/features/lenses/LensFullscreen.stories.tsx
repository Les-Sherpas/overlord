import type { Meta, StoryObj } from "@storybook/react-vite";
import { useRef, useState } from "react";
import { expect, userEvent, within } from "storybook/test";
import { LensFullscreen, LensFullscreenButton } from "./LensFullscreen";

const ROWS = Array.from({ length: 40 }, (_, i) => `Row ${i + 1}: build, lint and unit checks`);

function Demo({ opened = false }: { readonly opened?: boolean }) {
  const [open, setOpen] = useState(opened);
  const button = useRef<HTMLButtonElement>(null);
  return (
    <div className="reading flex items-center gap-2 p-4">
      <span className="font-medium text-muted-foreground">Checks</span>
      <LensFullscreenButton onClick={() => setOpen(true)} ref={button} title="Checks" />
      <LensFullscreen finalFocus={button} onOpenChange={setOpen} open={open} title="Checks">
        <ul className="flex flex-col gap-2">
          {ROWS.map((row) => (
            <li key={row}>{row}</li>
          ))}
        </ul>
      </LensFullscreen>
    </div>
  );
}

const meta = {
  component: Demo,
  title: "Organisms/Lenses/LensFullscreen",
} satisfies Meta<typeof Demo>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The button beside a lens's title: the design system's xs icon button, ghost. */
export const Button: Story = {};

/** The button, in the dark. */
export const ButtonDark: Story = { globals: { theme: "dark" } };

/** Open: the whole viewport, a title bar with Close, a body that scrolls. Esc, Close and back close it. */
export const Overlay: Story = {
  args: { opened: true },
  play: async ({ canvasElement }) => {
    await userEvent.keyboard("{Escape}");
    await expect(within(canvasElement.ownerDocument.body).queryByRole("dialog")).toBeNull();
  },
};

/** The overlay, in the dark. */
export const OverlayDark: Story = { args: { opened: true }, globals: { theme: "dark" } };
