import type { Meta, StoryObj } from "@storybook/react-vite";
import { CatsSection } from "./CatsSection";
import { resetCatsRoster, setCats } from "./store";

/** The section saves to this browser at once: each story starts from the four default cats, on. */
const meta = {
  beforeEach: () => {
    setCats(true);
    resetCatsRoster();
  },
  component: CatsSection,
  title: "Organisms/Cats/CatsSection",
} satisfies Meta<typeof CatsSection>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};

/** The strip turned off: the roster stays editable. */
export const Off: Story = { beforeEach: () => setCats(false) };
