import type { Meta, StoryObj } from "@storybook/react-vite";
import { ClockIcon, HandIcon, ServerIcon } from "lucide-react";
import { useEffect, useState } from "react";
import { type StateLook, StateTag } from "./StateTag";

const TONES = ["outline", "ghost", "ok", "warn", "info", "destructive", "purple"] as const;
const LOOKS = ["chip", "bracket", "lead", "aside"] as const;

const meta = {
  title: "Molecules/StateTag",
  component: StateTag,
  args: { tone: "outline", word: "testing" },
  argTypes: {
    look: { control: "inline-radio", options: LOOKS },
    tone: { control: "select", options: TONES },
  },
} satisfies Meta<typeof StateTag>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A neutral chip. */
export const Chip: Story = {};

/** Every tone in every look: chip, bracket, the row's lead line and the muted aside line. */
export const EveryToneAndLook: Story = {
  render: () => (
    <div className="grid grid-cols-4 gap-x-6 gap-y-2">
      {TONES.map((tone) =>
        LOOKS.map((look) => (
          <StateTag key={`${tone}-${look}`} look={look} tone={tone} word={tone} />
        )),
      )}
    </div>
  ),
};

/** Tags that wait carry an icon. */
export const WithIcon: Story = {
  render: () => (
    <div className="flex flex-wrap gap-2">
      <StateTag icon={ClockIcon} tone="outline" word="waiting" />
      <StateTag icon={HandIcon} tone="warn" word="blocked" />
      <StateTag icon={HandIcon} look="lead" tone="warn" word="blocked" />
    </div>
  ),
};

/** A held state reads grey whatever its tone. */
export const Quiet: Story = {
  render: () => (
    <div className="flex flex-wrap items-center gap-3">
      <StateTag quiet={true} tone="destructive" word="ci failed" />
      <StateTag look="bracket" quiet={true} tone="ok" word="on" />
      <StateTag look="lead" quiet={true} tone="destructive" word="ci failed" />
    </div>
  ),
};

/** A second fact after a rule, a hidden prefix for a screen reader and a title of its own: a node's badge. */
export const WithDetail: Story = {
  args: {
    detail: "node asleep",
    icon: ServerIcon,
    srPrefix: "Runs on node ",
    title: "server-eu · parked since 07:53 · load 1.87",
    word: "server-eu",
  },
};

/** A long word cut to a narrow column, whole in its title. */
export const Truncated: Story = {
  args: { word: "Working on the redirect guard" },
  render: (args) => (
    <div className="w-28">
      <StateTag {...args} />
    </div>
  ),
};

const STEPS: readonly StateLook[] = [
  { tone: "outline", word: "implementing" },
  { icon: ClockIcon, tone: "outline", word: "waiting" },
  { tone: "ok", word: "merged" },
];

/** A live update: the new tag rises in over the one it replaced, which fades out. */
function Swapping() {
  const [step, setStep] = useState(0);
  useEffect(() => {
    const timer = window.setInterval(() => setStep((s) => (s + 1) % STEPS.length), 1600);
    return () => window.clearInterval(timer);
  }, []);
  const now = STEPS[step];
  const before = STEPS[(step + STEPS.length - 1) % STEPS.length] ?? null;
  return now === undefined ? null : <StateTag key={step} {...now} from={before} />;
}

export const Swap: Story = { render: () => <Swapping /> };
