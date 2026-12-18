import type { Meta, StoryObj } from "@storybook/react-vite";
import { CatStripGate } from "./CatStripGate";
import { setCats } from "./store";

const meta = {
  title: "Molecules/Cats/CatStripGate",
  component: CatStripGate,
  decorators: [
    (Story) => (
      <div className="flex h-48 flex-col justify-end border-b">
        <Story />
      </div>
    ),
  ],
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof CatStripGate>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The cats walking the floor, as Settings → Appearance turns them on. */
export const On: Story = {
  beforeEach: () => {
    setCats(true);
    return () => setCats(false);
  },
};

/** Off: nothing is drawn, nothing downloaded. */
export const Off: Story = { beforeEach: () => setCats(false) };
