import type { Meta, StoryObj } from "@storybook/react-vite";
import { NeedsBand } from "@/components/molecules/NeedsBand";
import { ASKS } from "@/features/questions/fixtures";
import { withPanel } from "../../../.storybook/app";
import { AskPointerRow } from "./AskPointerRow";

const [ASK] = ASKS;
if (ASK === undefined) {
  throw new Error("the questions fixtures hold no ask");
}

const meta = {
  args: { ask: ASK, first: true },
  component: AskPointerRow,
  decorators: [
    withPanel,
    (Story) => (
      <div className="w-full max-w-2xl p-4">
        <NeedsBand
          label="Needs you"
          line="Lead asks"
          noun="what needs you"
          rows={[<Story key="ask" />]}
        />
      </div>
    ),
  ],
  parameters: { layout: "fullscreen" },
  title: "Molecules/Asks/AskPointerRow",
} satisfies Meta<typeof AskPointerRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The first ask of a Needs you strip: who asks, its question, its age, Open as the primary button. */
export const First: Story = {};

/** A later one: Open quiet. */
export const Later: Story = { args: { first: false } };

/** The same in the dark. */
export const FirstDark: Story = { globals: { theme: "dark" } };

/** On the asking session's own page: no name, the question itself the button. */
export const Unnamed: Story = { args: { named: false } };

/** On a phone. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
