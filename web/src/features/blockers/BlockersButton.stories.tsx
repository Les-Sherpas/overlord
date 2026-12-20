import type { BlockerJson } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { HeaderEdgeContext, PageHeader } from "@/components/organisms/PageHeader";
import { withDock } from "../../../.storybook/dock";
import { BlockersButton } from "./BlockersButton";
import { BLOCKERS } from "./fixtures";

function api(blockers: readonly BlockerJson[]) {
  return {
    "GET /api/approvals": { approvals: [] },
    "GET /api/node-approvals": { approvals: [] },
    "GET /api/snapshot": { ...fixture, blockers },
  };
}

/** A page head with the Blockers button at its edge, as the shell draws it. */
function Head() {
  return (
    <HeaderEdgeContext
      value={{
        bell: null,
        blockers: <BlockersButton />,
        dockToggle: null,
        messagePins: null,
        questions: null,
      }}
    >
      <div className="h-[36rem] overflow-hidden p-4">
        <PageHeader title="Tasks" />
      </div>
    </HeaderEdgeContext>
  );
}

const meta = {
  component: BlockersButton,
  decorators: [withDock],
  render: () => <Head />,
  parameters: { dock: { folded: true }, layout: "fullscreen" },
  title: "Organisms/Blockers/BlockersButton",
} satisfies Meta<typeof BlockersButton>;

export default meta;
type Story = StoryObj<typeof meta>;

async function openList(canvasElement: HTMLElement) {
  await userEvent.click(await within(canvasElement).findByRole("button", { name: /blockers?$/u }));
}

/** Nothing holds a task: nothing is drawn. */
export const Nothing: Story = { parameters: { api: api([]) } };

/** Only a wait: the count in the info (blue) tone. */
export const OnlyAWait: Story = { parameters: { api: api(BLOCKERS.slice(0, 2)) } };

/** A refusing rule among them: the count in the warn (amber) tone. */
export const WithARule: Story = { parameters: { api: api(BLOCKERS.slice(0, 3)) } };

/** A broken agent among them: the count in the danger (red) tone. */
export const Broken: Story = { parameters: { api: api(BLOCKERS) } };

/** The list open: a link, a probe that does not run, a rule's refused call, and a broken agent the ladder told the user of. */
export const Open: Story = {
  ...Broken,
  play: async ({ canvasElement }) => {
    await openList(canvasElement);
    await expect(
      await within(document.body).findByRole("dialog", { name: "Blockers" }),
    ).toBeTruthy();
  },
};

/** The open list in the dark. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };

/** The open list on a phone: a sheet from the bottom edge. */
export const OpenOnAPhone: Story = {
  ...Open,
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

const PROVIDER_INCIDENT: BlockerJson = {
  clears: { kind: "provider", ref: null },
  detail: "429 Too Many Requests: rate_limit_error",
  done_button: false,
  will_not_fire: null,
  id: "B21",
  kind: "broken-infra",
  name: "provider-incident",
  owner: null,
  probe: null,
  prose: "Eve is stuck on the model provider: 429 Too Many Requests: rate_limit_error",
  raised: new Date(Date.now() - 6 * 60_000).toISOString(),
  raised_by: "overlord",
  rule: null,
  rung: 0,
  session: "Eve",
  slug: "cache-bust",
  target: null,
  tone: "danger",
};

/** A provider incident: its card clears by itself once the provider recovers, and asks the main session to switch the session's model. */
export const ProviderIncident: Story = {
  ...Open,
  parameters: { api: api([PROVIDER_INCIDENT]) },
};
