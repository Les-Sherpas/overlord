import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useEffect } from "react";
import { expect, waitFor } from "storybook/test";
import { DOCK_API, DockHost, withDock } from "../../../.storybook/dock";
import { BREW, MERGE, TAB_ASKS } from "../questions/fixtures";
import { useDock } from "./DockProvider";

/** The dock with its Questions tab opened beside the Dashboard, as the head's ? button opens it. */
function WithQuestions() {
  const dock = useDock();
  // biome-ignore lint/correctness/useExhaustiveDependencies: opens once, when the story mounts.
  useEffect(() => dock.readers.open("questions", null), []);
  return <DockHost />;
}

const meta = {
  component: WithQuestions,
  decorators: [withDock],
  parameters: {
    api: {
      ...DOCK_API,
      "GET /api/approvals": { approvals: [MERGE] },
      "GET /api/node-approvals": { approvals: [BREW] },
      "GET /api/snapshot": { ...fixture, asks: TAB_ASKS },
    },
    layout: "fullscreen",
  },
  title: "Templates/Dock/DockTransitions",
} satisfies Meta<typeof WithQuestions>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The dock with Questions open beside the Dashboard, at rest: drive it by hand (tabs, rows, ↑ ↓, Esc, Delete). */
export const Open: Story = {};

/**
 * Tab switch: the body picked fades in from its side of the strip (8px, 150ms) while the one left fades out the other
 * way (100ms), and the underline travels between the tabs. Reduced motion keeps the fades and moves the underline at once.
 */
export const TabSwitch: Story = {
  play: async ({ canvas, userEvent }) => {
    const questions = await canvas.findByRole("tab", { name: "Questions" });
    await userEvent.click(canvas.getByRole("tab", { name: "Dashboard" }));
    await userEvent.click(questions);
    await waitFor(() => expect(questions.getAttribute("aria-selected")).toBe("true"));
  },
};

/** Push: a row opens its reader, which slides in from the right over the list as it recedes; Escape plays it back. */
export const Push: Story = {
  play: async ({ canvas, userEvent }) => {
    const panel = await canvas.findByRole("tabpanel", { name: "Questions" });
    const [row] = await waitFor(() => {
      const rows = panel.querySelectorAll<HTMLElement>("[data-reader-row]");
      expect(rows.length).toBeGreaterThan(0);
      return [...rows];
    });
    if (row !== undefined) {
      await userEvent.click(row);
    }
    await waitFor(() => expect(panel.querySelector("[data-surface=list]")).toBeNull());
    await userEvent.keyboard("{ArrowDown}");
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(panel.querySelector("[data-surface=reader]")).toBeNull());
  },
};

/** A tab that closes fades out of the strip and the tabs after it close up; the Dashboard's body fades in. */
export const CloseTab: Story = {
  play: async ({ canvas, userEvent }) => {
    const questions = await canvas.findByRole("tab", { name: "Questions" });
    questions.focus();
    await userEvent.keyboard("{Delete}");
    await waitFor(() => expect(canvas.queryByRole("tab", { name: "Questions" })).toBeNull());
  },
};
