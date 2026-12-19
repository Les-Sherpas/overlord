import type { AskJson, NodeApproval, UserApproval } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { HeaderEdgeContext, PageHeader } from "@/components/organisms/PageHeader";
import { withDock } from "../../../.storybook/dock";
import { ASKS, BREW, LENS_ASK, LENS_READ, MERGE } from "./fixtures";
import { QuestionsButton } from "./QuestionsButton";

function api(
  asks: readonly AskJson[],
  approvals: readonly UserApproval[] = [],
  nodes: readonly NodeApproval[] = [],
) {
  return {
    "GET /api/approvals": { approvals },
    "GET /api/lenses/tasks-panel": LENS_READ,
    "GET /api/node-approvals": { approvals: nodes },
    "GET /api/snapshot": { ...fixture, asks },
  };
}

/** A page head with the Questions button at its edge, as the shell draws it. */
function Head() {
  return (
    <HeaderEdgeContext
      value={{
        bell: null,
        blockers: null,
        dockToggle: null,
        messagePins: null,
        questions: <QuestionsButton />,
      }}
    >
      <div className="h-96 overflow-hidden p-4">
        <PageHeader title="Tasks" />
      </div>
    </HeaderEdgeContext>
  );
}

const meta = {
  component: QuestionsButton,
  decorators: [withDock],
  render: () => <Head />,
  parameters: { dock: { folded: true }, layout: "fullscreen" },
  title: "Organisms/Questions/QuestionsButton",
} satisfies Meta<typeof QuestionsButton>;

export default meta;
type Story = StoryObj<typeof meta>;

async function openList(canvasElement: HTMLElement) {
  const button = await within(canvasElement).findByRole("button", {
    name: /waiting on you|^Questions$/u,
  });
  await userEvent.click(button);
}

/** Nothing waits: a quiet icon with no count. */
export const Nothing: Story = { parameters: { api: api([]) } };

/** Nothing waits, the list open: one line. */
export const NothingOpen: Story = {
  parameters: { api: api([]) },
  play: async ({ canvasElement }) => {
    await openList(canvasElement);
    await expect(await within(document.body).findByText("Nothing waits on you.")).toBeTruthy();
  },
};

/** Three asks and two approvals waiting, closed: the count in the warn tone. */
export const Waiting: Story = { parameters: { api: api(ASKS, [MERGE], [BREW]) } };

/** The same in the dark. */
export const WaitingDark: Story = { ...Waiting, globals: { theme: "dark" } };

/** The list open: the main session's asks first (one past a day, in warn), then the approvals. */
export const Open: Story = {
  ...Waiting,
  play: async ({ canvasElement }) => {
    await openList(canvasElement);
  },
};

/** The open list in the dark. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };

/** The open list on a phone: a sheet from the bottom edge. */
export const OpenOnAPhone: Story = {
  ...Open,
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** A lens ask, answered in its row: the lens's live frame, then its buttons, a note and Decline. */
export const OpenWithLens: Story = {
  parameters: { api: api([LENS_ASK]) },
  play: async ({ canvasElement }) => {
    await openList(canvasElement);
  },
};

/** The same lens in the dark. */
export const OpenWithLensDark: Story = { ...OpenWithLens, globals: { theme: "dark" } };

/** The same lens on a phone's sheet. */
export const OpenWithLensOnAPhone: Story = {
  ...OpenWithLens,
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** A form that is no lens, drawn in place with Send and Decline. */
export const OpenWithForm: Story = {
  parameters: { api: api([ASKS[1] as AskJson]) },
  play: async ({ canvasElement }) => {
    await openList(canvasElement);
  },
};
