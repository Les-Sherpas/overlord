import type { AskJson } from "@overlord/api/client/types.gen";
import { NO_VOCAB } from "@overlord/api/vocab";
import { askItem } from "@overlord/core/questions/useQuestionItems";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPanel } from "../../../.storybook/app";
import { withDock } from "../../../.storybook/dock";
import { AskAnswerRow } from "./AskAnswerRow";
import { ASKS, CARD_ASK } from "./fixtures";

const NOW = Date.now();
const [DEPLOY, KEY] = ASKS as readonly [AskJson, AskJson, AskJson];

/** The row's props for `ask`, asked by the main session. */
function row(ask: AskJson) {
  return {
    ask,
    asker: "Lead",
    item: askItem(ask, "Lead", NO_VOCAB, NOW),
    now: NOW,
    pointed: false,
  };
}

const meta = {
  args: row(DEPLOY),
  component: AskAnswerRow,
  decorators: [
    withPanel,
    withDock,
    (Story) => (
      <ul className="flex w-96 flex-col rounded-lg bg-popover text-sm ring-1 ring-foreground/10">
        <Story />
      </ul>
    ),
  ],
  title: "Organisms/Questions/AskAnswerRow",
} satisfies Meta<typeof AskAnswerRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A form ask: its question, its fields in place, Send, Decline and Cite. */
export const Form: Story = {};

/** The same in the dark. */
export const FormDark: Story = { globals: { theme: "dark" } };

/** Waiting past a day: the warn bar and age. */
export const Stale: Story = { args: row(KEY) };

/** A card: the chat's card, its buttons, a note, Decline. */
export const Card: Story = { args: row(CARD_ASK) };

/** The same in the dark. */
export const CardDark: Story = { ...Card, globals: { theme: "dark" } };
