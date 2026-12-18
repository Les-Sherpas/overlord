import type { Meta, StoryObj } from "@storybook/react-vite";
import { LevelBadge } from "./LevelBadge";

const LEVELS = ["CRITICAL", "HIGH", "MEDIUM", "LOW", "NONE"] as const;

const meta = {
  args: { level: "HIGH" },
  argTypes: { level: { control: "select", options: LEVELS } },
  component: LevelBadge,
  title: "Molecules/Inbox/LevelBadge",
} satisfies Meta<typeof LevelBadge>;

export default meta;
type Story = StoryObj<typeof meta>;

/** High: three bars in the warn hue, named. */
export const High: Story = {};

/** Every level as a column draws it: critical the one loud thing, none nothing but a word to a screen reader. */
export const Levels: Story = {
  render: () => (
    <div className="flex flex-col items-start gap-2">
      {LEVELS.map((level) => (
        <LevelBadge key={level} level={level} />
      ))}
    </div>
  ),
};

/** The same in the dark. */
export const LevelsDark: Story = { ...Levels, globals: { theme: "dark" } };

/** None where it must still show: empty bars on a control, empty bars and its name in a menu. */
export const NoneShown: Story = {
  render: () => (
    <div className="flex flex-col items-start gap-2">
      <LevelBadge level="NONE" none="bars" />
      <LevelBadge level="NONE" none="named" />
    </div>
  ),
};

/** `brief` on a phone: the marks alone, the words said to a screen reader. */
export const BriefOnAPhone: Story = {
  ...Levels,
  globals: { viewport: { value: "mobile1" } },
  render: () => (
    <div className="flex flex-col items-start gap-2">
      {LEVELS.map((level) => (
        <LevelBadge brief key={level} level={level} />
      ))}
    </div>
  ),
};
