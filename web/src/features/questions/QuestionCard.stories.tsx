import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import {
  CHOICE_FIVE_Q,
  CHOICE_Q,
  DONE_Q,
  DRAFT_Q,
  GO_Q,
  MULTI_Q,
  VALUE_DATE_Q,
  VALUE_Q,
} from "./fixtures";
import { QuestionCard } from "./QuestionCard";

const meta = {
  args: {
    answer: null,
    onDismiss: fn(),
    onSend: fn(),
    question: GO_Q,
    session: "Lead",
    state: "open",
    urgent: null,
  },
  component: QuestionCard,
  decorators: [
    withPanel,
    (Story) => (
      <div className="w-[600px] max-w-full">
        <Story />
      </div>
    ),
  ],
  title: "Organisms/Questions/QuestionCard",
} satisfies Meta<typeof QuestionCard>;

export default meta;
type Story = StoryObj<typeof meta>;

const URGENT = "The window closes at 18:00; after that it waits until Monday.";

/** Go: open, its controls live. */
export const Go: Story = { args: { question: GO_Q } };

/** Go in the dark. */
export const GoDark: Story = { args: { question: GO_Q }, globals: { theme: "dark" } };

/** Go on a phone. */
export const GoPhone: Story = {
  args: { question: GO_Q },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** Go: answered, controls disabled, what was sent shown. */
export const GoAnswered: Story = {
  args: { answer: { action: "go", note: "after lunch" }, question: GO_Q, state: "answered" },
};

/** Go: dismissed without an answer. */
export const GoDismissed: Story = { args: { question: GO_Q, state: "dismissed" } };

/** Go: withdrawn by the asker. */
export const GoSuperseded: Story = { args: { question: GO_Q, state: "superseded" } };

/** Go: urgent, the reason in a danger box and the card's border red. */
export const GoUrgent: Story = { args: { question: GO_Q, urgent: URGENT } };

/** Choice: open, its controls live. */
export const Choice: Story = { args: { question: CHOICE_Q } };

/** Choice in the dark. */
export const ChoiceDark: Story = { args: { question: CHOICE_Q }, globals: { theme: "dark" } };

/** Choice on a phone. */
export const ChoicePhone: Story = {
  args: { question: CHOICE_Q },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** Choice: answered, controls disabled, what was sent shown. */
export const ChoiceAnswered: Story = {
  args: { answer: { choice: "rolling" }, question: CHOICE_Q, state: "answered" },
};

/** Choice: dismissed without an answer. */
export const ChoiceDismissed: Story = { args: { question: CHOICE_Q, state: "dismissed" } };

/** Choice: withdrawn by the asker. */
export const ChoiceSuperseded: Story = { args: { question: CHOICE_Q, state: "superseded" } };

/** Choice: urgent, the reason in a danger box and the card's border red. */
export const ChoiceUrgent: Story = { args: { question: CHOICE_Q, urgent: URGENT } };

/** Multi: open, its controls live. */
export const Multi: Story = { args: { question: MULTI_Q } };

/** Multi in the dark. */
export const MultiDark: Story = { args: { question: MULTI_Q }, globals: { theme: "dark" } };

/** Multi on a phone. */
export const MultiPhone: Story = {
  args: { question: MULTI_Q },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** Multi: answered, controls disabled, what was sent shown. */
export const MultiAnswered: Story = {
  args: {
    answer: { backoff: "linear", dead: "drop", retries: "5" },
    question: MULTI_Q,
    state: "answered",
  },
};

/** Multi: dismissed without an answer. */
export const MultiDismissed: Story = { args: { question: MULTI_Q, state: "dismissed" } };

/** Multi: withdrawn by the asker. */
export const MultiSuperseded: Story = { args: { question: MULTI_Q, state: "superseded" } };

/** Multi: urgent, the reason in a danger box and the card's border red. */
export const MultiUrgent: Story = { args: { question: MULTI_Q, urgent: URGENT } };

/** Value: open, its controls live. */
export const Value: Story = { args: { question: VALUE_Q } };

/** Value in the dark. */
export const ValueDark: Story = { args: { question: VALUE_Q }, globals: { theme: "dark" } };

/** Value on a phone. */
export const ValuePhone: Story = {
  args: { question: VALUE_Q },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** Value: answered, controls disabled, what was sent shown. */
export const ValueAnswered: Story = {
  args: { answer: { value: "300" }, question: VALUE_Q, state: "answered" },
};

/** Value: dismissed without an answer. */
export const ValueDismissed: Story = { args: { question: VALUE_Q, state: "dismissed" } };

/** Value: withdrawn by the asker. */
export const ValueSuperseded: Story = { args: { question: VALUE_Q, state: "superseded" } };

/** Value: urgent, the reason in a danger box and the card's border red. */
export const ValueUrgent: Story = { args: { question: VALUE_Q, urgent: URGENT } };

/** ValueDate: open, its controls live. */
export const ValueDate: Story = { args: { question: VALUE_DATE_Q } };

/** ValueDate in the dark. */
export const ValueDateDark: Story = {
  args: { question: VALUE_DATE_Q },
  globals: { theme: "dark" },
};

/** ValueDate on a phone. */
export const ValueDatePhone: Story = {
  args: { question: VALUE_DATE_Q },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** ValueDate: answered, controls disabled, what was sent shown. */
export const ValueDateAnswered: Story = {
  args: { answer: { value: "2026-12-24" }, question: VALUE_DATE_Q, state: "answered" },
};

/** ValueDate: dismissed without an answer. */
export const ValueDateDismissed: Story = { args: { question: VALUE_DATE_Q, state: "dismissed" } };

/** ValueDate: withdrawn by the asker. */
export const ValueDateSuperseded: Story = { args: { question: VALUE_DATE_Q, state: "superseded" } };

/** ValueDate: urgent, the reason in a danger box and the card's border red. */
export const ValueDateUrgent: Story = { args: { question: VALUE_DATE_Q, urgent: URGENT } };

/** Draft: open, its controls live. */
export const Draft: Story = { args: { question: DRAFT_Q } };

/** Draft in the dark. */
export const DraftDark: Story = { args: { question: DRAFT_Q }, globals: { theme: "dark" } };

/** Draft on a phone. */
export const DraftPhone: Story = {
  args: { question: DRAFT_Q },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** Draft: answered, controls disabled, what was sent shown. */
export const DraftAnswered: Story = {
  args: {
    answer: { action: "send", text: "Release 13.2.0 is live. Rollback is one command." },
    question: DRAFT_Q,
    state: "answered",
  },
};

/** Draft: dismissed without an answer. */
export const DraftDismissed: Story = { args: { question: DRAFT_Q, state: "dismissed" } };

/** Draft: withdrawn by the asker. */
export const DraftSuperseded: Story = { args: { question: DRAFT_Q, state: "superseded" } };

/** Draft: urgent, the reason in a danger box and the card's border red. */
export const DraftUrgent: Story = { args: { question: DRAFT_Q, urgent: URGENT } };

/** Done: open, its controls live. */
export const Done: Story = { args: { question: DONE_Q } };

/** Done in the dark. */
export const DoneDark: Story = { args: { question: DONE_Q }, globals: { theme: "dark" } };

/** Done on a phone. */
export const DonePhone: Story = {
  args: { question: DONE_Q },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** Done: answered, controls disabled, what was sent shown. */
export const DoneAnswered: Story = {
  args: { answer: { action: "done" }, question: DONE_Q, state: "answered" },
};

/** Done: dismissed without an answer. */
export const DoneDismissed: Story = { args: { question: DONE_Q, state: "dismissed" } };

/** Done: withdrawn by the asker. */
export const DoneSuperseded: Story = { args: { question: DONE_Q, state: "superseded" } };

/** Done: urgent, the reason in a danger box and the card's border red. */
export const DoneUrgent: Story = { args: { question: DONE_Q, urgent: URGENT } };

/** A choice of five options: no one-tap row, the radio group alone. */
export const ChoiceFive: Story = { args: { question: CHOICE_FIVE_Q } };

/** Gone: the asking session ended with the question open. */
export const Gone: Story = { args: { state: "gone" } };

/** A refused send: the card keeps what was typed and says why. */
export const Refused: Story = {
  args: {
    failure: "Your answer didn't land: that answer does not fit this question.",
    question: CHOICE_Q,
  },
};
