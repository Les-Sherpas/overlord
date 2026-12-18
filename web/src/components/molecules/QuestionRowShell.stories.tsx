import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { Age } from "@/components/atoms/Age";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { QuestionRowShell } from "@/components/molecules/QuestionRowShell";

const NOW = Date.parse("2027-01-15T12:00:00Z");

const meta = {
  title: "Molecules/QuestionRowShell",
  component: QuestionRowShell,
  args: {
    age: <Age at="2027-01-15T10:00:00Z" now={NOW} verb="asked" />,
    asker: "Lead",
    children: (
      <>
        <Button size="sm">Now</Button>
        <Button size="sm" variant="outline">
          Tonight
        </Button>
      </>
    ),
    summary: "Billing v2 is merged. Deploy it to production now?",
  },
  argTypes: { age: { control: false }, body: { control: false }, chip: { control: false } },
  decorators: [
    (Story) => (
      <ul className="flex w-96 flex-col rounded-lg bg-popover text-sm ring-1 ring-foreground/10">
        <Story />
      </ul>
    ),
  ],
} satisfies Meta<typeof QuestionRowShell>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Who asks and since when, the question, its answers. */
export const Question: Story = {};

/** The same in the dark. */
export const QuestionDark: Story = { globals: { theme: "dark" } };

/** A question cut at three lines, Show all under it. */
export const Long: Story = {
  args: {
    summary:
      "Billing v2 is merged and its migration ran on staging without a lock past 40 ms. The release window closes at 18:00, the on-call is Ann until then, and the feature flag defaults off for every workspace. Deploy it to production now, or wait for tonight's window after 22:00 when the traffic is a tenth of the day's?",
  },
};

/** Waiting past a day: the warn bar and age. */
export const Stale: Story = {
  args: { age: <Age at="2027-01-13T10:00:00Z" now={NOW} stale verb="asked" />, bar: "warn" },
};

/** A broken card: the red bar, a chip, the exact call in mono, and why the last answer failed. */
export const Broken: Story = {
  args: {
    bar: "danger",
    chip: <Badge variant="destructive">broken</Badge>,
    detail: "overlord merge admin ask --repo Les-Sherpas/overlord --pr 142",
    failure: "Your answer didn't land: overlordd answered 409.",
  },
};

/** The whole row a link: a click anywhere follows it, the controls drawn over that band. */
export const Linked: Story = {
  args: { link: { follow: fn(), href: "/sessions/Lead", title: "Open Lead's chat" } },
};
