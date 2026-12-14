import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";
import { AskCard } from "./AskCard";

/** A yes/no, as the main session asks one: one radio pair, her pick preselected. */
const YES_NO =
  '<form><h3>Clone the work lanes over https too?</h3><p>The merge queue clones over ssh today; https needs no key on a new Mac.</p><label><input type="radio" name="https" value="yes" checked> Yes, both</label><label><input type="radio" name="https" value="no"> No, ssh only</label></form>';

/** Four decisions at once, each a fieldset, the main session's picks preselected, with context the user reads first. */
const DECISIONS = `<form><h2>Four decisions for the ask tool</h2>
<p>Each blocks part of the work; my pick is preselected.</p>
<table><tr><th>Option</th><th>Main waits</th><th>Visible in Brief</th></tr><tr><td>Async</td><td>no</td><td>yes</td></tr><tr><td>Blocking</td><td>yes</td><td>yes</td></tr></table>
<fieldset><legend>A. How the main session asks</legend><label><input type="radio" name="a" value="async" checked> Async: the answer arrives as her next message</label><label><input type="radio" name="a" value="blocking"> Blocking: she waits for it</label></fieldset>
<fieldset><legend>B. The plugin that breaks ask</legend><label><input type="radio" name="b" value="disable" checked> Disable it</label><label><input type="radio" name="b" value="overlay"> Overlay its config</label></fieldset>
<fieldset><legend>C. Who may ask</legend><label><input type="checkbox" name="c" value="lead" checked> The main</label><label><input type="checkbox" name="c" value="reviewers"> Reviewers</label></fieldset>
<fieldset><legend>D. Old inline_ask calls</legend><select name="d"><option value="lines" selected>Plain tool lines</option><option value="cards">Yes/no cards</option></select></fieldset>
<label>Anything else? <textarea name="note"></textarea></label></form>`;

/** Triage: one card per pull request, Yes merges it. */
const DECK = `<form><h3>Merge these?</h3><booldeck>
<card name="pr-731"><p>#731 Split Roles &amp; models</p><pre>12 files, +340 −120</pre></card>
<card name="pr-732"><p>#732 Dismissible notifications</p><ul><li>web only</li><li>green</li></ul></card>
<card name="pr-733"><p>#733 POST /api/verb</p></card>
</booldeck></form>`;

/** Each story's own ask id: the drafts are kept by id, so two stories never share one. */
let nextId = 0;
const pending = (html: string) => {
  nextId += 1;
  return { session: "Lead", call: `toolu_${nextId}`, created: null, html, id: nextId };
};

const meta = {
  args: {
    act: fn(),
    session: "Lead",
    answer: undefined,
    followed: false,
    superseded: false,
    html: YES_NO,
    pending: pending(YES_NO),
    project: "/test/x",
  },
  component: AskCard,
  decorators: [
    (Story) => (
      <div className="reading w-[min(48rem,90vw)]">
        <Story />
      </div>
    ),
  ],
  title: "Features/Chat/AskCard",
} satisfies Meta<typeof AskCard>;

export default meta;
type Story = StoryObj<typeof meta>;

export const YesNo: Story = {};

/** Today's A/B/C/D: four decisions and a note in one card, a table for context. */
export const Decisions: Story = {
  args: { html: DECISIONS, pending: pending(DECISIONS) },
  play: async ({ canvasElement, args }) => {
    const card = within(canvasElement);
    await userEvent.type(
      card.getByRole("textbox", { name: "A. How the main session asks: other answer" }),
      "Both",
    );
    await expect(
      card.getByRole("radio", { name: "Async: the answer arrives as her next message" }),
    ).not.toBeChecked();
    await userEvent.click(card.getByRole("button", { name: /Send/u }));
    await expect(args.act).toHaveBeenCalledOnce();
  },
};

/** Triage: ← and → answer each card, as a card deck swipes. */
export const Booldeck: Story = {
  args: { html: DECK, pending: pending(DECK) },
  play: async ({ canvasElement }) => {
    const card = within(canvasElement);
    const yes = card.getAllByRole("button", { name: "Yes" });
    await userEvent.click(yes[0] as HTMLElement);
    await expect(yes[0]).toHaveAttribute("aria-pressed", "true");
    await userEvent.keyboard("{ArrowLeft}");
    await expect(card.getAllByRole("button", { name: "No" })[0]).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  },
};

/** On a phone: full width, 44px targets, Send and Dismiss kept in reach. */
export const Phone: Story = {
  args: { html: DECISIONS, pending: pending(DECISIONS) },
  decorators: [
    (Story) => (
      <div className="reading w-[375px]">
        <Story />
      </div>
    ),
  ],
};

export const Answered: Story = {
  args: {
    answer: {
      kind: "answered",
      lines: [
        "A. How the main session asks: Async: the answer arrives as her next message",
        "B. The plugin that breaks ask: Disable it",
        "C. Who may ask: The lead",
        "D. Old inline_ask calls: Plain tool lines",
      ],
    },
    html: DECISIONS,
    pending: undefined,
  },
};

export const Dismissed: Story = { args: { answer: { kind: "dismissed" }, pending: undefined } };

/** Her session moved on before the user answered: the form stays, read-only. */
export const Closed: Story = { args: { followed: true, pending: undefined } };

/** She asked again before the user answered: the newer ask replaced this one, which stays read-only. */
export const Superseded: Story = { args: { superseded: true, pending: undefined } };

/** Just asked: overlordd keeps it in a moment. */
export const Opening: Story = { args: { pending: undefined } };
