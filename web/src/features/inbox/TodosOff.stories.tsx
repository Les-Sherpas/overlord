import { NO_VOCAB } from "@overlord/api/vocab";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { TodosOff } from "./TodosOff";

const meta = {
  args: {
    hrefOf: () => "#",
    open: fn(),
    project: "/test/workspace",
    vigie: false,
    vocab: NO_VOCAB,
  },
  component: TodosOff,
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
  title: "Pages/Inbox/TodosOff",
} satisfies Meta<typeof TodosOff>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Vigie, which holds the todos, is switched off: the way to its integration settings. */
export const Off: Story = {};

/** The same in the dark. */
export const OffDark: Story = { globals: { theme: "dark" } };

/** Vigie is on but the todos are hidden: the way to the Panel settings. */
export const Vigie: Story = { args: { vigie: true } };

/** On a phone. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
