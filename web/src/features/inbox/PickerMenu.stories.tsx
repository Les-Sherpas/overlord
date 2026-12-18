import { NO_VOCAB } from "@overlord/api/vocab";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, screen, userEvent, within } from "storybook/test";
import { LevelBadge } from "./LevelBadge";
import { Face, LevelOptions, PickerMenu, StateOptions } from "./PickerMenu";
import { TodoStateBadge } from "./TodoStateBadge";

const meta = {
  args: {
    children: <LevelOptions />,
    face: (
      <Face label="Priority of Answer billing thread: medium" variant="chip">
        <LevelBadge level="MEDIUM" />
      </Face>
    ),
    onPick: fn(),
    title: "Priority",
    value: "MEDIUM",
  },
  argTypes: { children: { control: false }, face: { control: false } },
  component: PickerMenu,
  title: "Molecules/Inbox/PickerMenu",
} satisfies Meta<typeof PickerMenu>;

export default meta;
type Story = StoryObj<typeof meta>;

async function openMenu(canvasElement: HTMLElement) {
  await userEvent.click(within(canvasElement).getByRole("button"));
  await expect(await screen.findByRole("menu")).toBeVisible();
}

/** Closed: the chip's face, its chevron always shown. */
export const Chip: Story = {};

/** A cell's face: the chevron only on hover, focus or while open. */
export const Cell: Story = {
  args: {
    face: (
      <Face label="Priority of Answer billing thread: medium" variant="cell">
        <LevelBadge level="MEDIUM" />
      </Face>
    ),
  },
};

/** The levels open, the current one checked. */
export const LevelsOpen: Story = { play: ({ canvasElement }) => openMenu(canvasElement) };

/** The same in the dark. */
export const LevelsOpenDark: Story = { ...LevelsOpen, globals: { theme: "dark" } };

/** The states open over a todo something else put in `ask`: that state first, disabled, with why. */
export const StatesOpen: Story = {
  args: {
    children: <StateOptions current="ask" vocab={NO_VOCAB} />,
    face: (
      <Face label="State of Answer billing thread: ask" variant="chip">
        <TodoStateBadge state="ask" vocab={NO_VOCAB} />
      </Face>
    ),
    title: "State",
    value: "ask",
  },
  play: ({ canvasElement }) => openMenu(canvasElement),
};
