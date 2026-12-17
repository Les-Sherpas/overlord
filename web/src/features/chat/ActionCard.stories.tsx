import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { ActionCard } from "./ActionCard";

/** A body with no style of its own: every element the base sheet styles, as an agent writes a report card. */
const UNSTYLED = `<h2>Tasks panel v2</h2>
<p>The panel lists every open task with its <a href="#pr">pull request</a> and its <code>merge</code> slot. <small>Built from main at 1a2b3c4.</small></p>
<blockquote>Loup: the board must say who has to move, not only what is red.</blockquote>
<ul><li>Columns: task, slot, review, CI</li><li>Sorted by who acts next</li></ul>
<ol><li>Install the plugin</li><li>Open the dock tab</li></ol>
<table><tr><th>Task</th><th>Slot</th><th>State</th></tr><tr><td>card-body-theme</td><td>#757</td><td>preparing</td></tr><tr><td>tasks-panel</td><td>#751</td><td>ready</td></tr></table>
<h3>Install</h3>
<pre>overlord plugin install tasks-panel</pre>
<hr>
<h4>Not done</h4>
<p>The phone layout drops the CI column.</p>`;

/** A body with its own inline sheet: the card's rules win over the base sheet. */
const STYLED = `<style>.hero{padding:16px;border-radius:8px;background:#5b21b6;color:#fff;font-family:Georgia,serif}</style>
<div class="hero"><h2>Release 13.2</h2><p>The card's own style wins over the theme.</p></div>`;

const meta = {
  args: {
    act: fn(),
    answer: undefined,
    card: { actions: [], body: UNSTYLED, id: "tasks-panel", title: "Tasks panel v2" },
    followed: false,
    pending: undefined,
    revised: false,
  },
  component: ActionCard,
  decorators: [
    (Story) => (
      <div className="reading w-[min(48rem,90vw)] bg-reading p-4">
        <Story />
      </div>
    ),
  ],
  title: "Features/Chat/ActionCard",
} satisfies Meta<typeof ActionCard>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Unstyled: Story = {};

export const OwnStyle: Story = {
  args: { card: { actions: [], body: STYLED, id: "release", title: "Release 13.2" } },
};
