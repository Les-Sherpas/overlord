import snapshotFixture from "@overlord/api/testing/fixtures/snapshot.json";
import atlasFixture from "@overlord/api/testing/fixtures/task-atlas.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, fn } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { withDock, withDockFrame } from "../../../.storybook/dock";
import type { TasksMode } from "./graph/graphStore";
import { TICKETS_VIEW, TicketsPage } from "./TicketsPage";

const sample = atlasFixture.shared;
const firstTask = snapshotFixture.table.subjects[0];
if (firstTask === undefined) throw new Error("Missing synthetic owner template");
const merge = sample.blockages.find((one) => one.case === "catalog_pr_merged");
if (merge === undefined) throw new Error("Missing synthetic merge condition");
const snapshot = snapshotOf({
  ...snapshotFixture,
  sections: { ...snapshotFixture.sections, graph: true },
  blockers: sample.relationships.flatMap((relation) => {
    const waiter = sample.tasks.find((one) => one.task_key === relation.waiter);
    return relation.bindings.flatMap(({ read_ref }) =>
      waiter === undefined || read_ref?.kind !== "blocker"
        ? []
        : [
            {
              id: read_ref.id,
              kind: "wait",
              tone: "warn",
              slug: waiter.slug,
              session: null,
              name: "Synthetic Atlas hold",
              target: null,
              prose: "Invented binding from the API fixture.",
              detail: null,
              owner: null,
              raised_by: "fixture",
              raised: sample.as_of,
              probe: null,
              rung: 0,
              rule: null,
              clears: { kind: "hand", ref: "invented record" },
              done_button: false,
            },
          ],
    );
  }),
  table: {
    ...snapshotFixture.table,
    subjects: sample.tasks.map((one) => ({
      ...firstTask,
      id: one.display_id,
      slug: one.slug,
      title: one.safe_title,
      closed: null,
      links: one.slug === atlasFixture.branch_reader.slug ? atlasFixture.branch_reader.links : [],
    })),
  },
});
const NOW = Date.parse(sample.as_of);

function Page({
  initial,
  shown = true,
  traceAtStart,
}: {
  readonly initial: TasksMode;
  readonly shown?: boolean;
  readonly traceAtStart?: string;
}) {
  const [mode, setMode] = useState(initial);
  const [view, setView] = useState(TICKETS_VIEW);
  const [task, setTask] = useState<string | null>(null);
  const [trace, setTrace] = useState(traceAtStart);
  return (
    <TicketsPage
      atlas={{ owner: "synthetic", trace, onTrace: setTrace }}
      hrefOf={() => "#"}
      hrefOfTicket={(slug) => `#${slug}`}
      mode={mode}
      now={NOW}
      onMode={setMode}
      onView={setView}
      open={fn()}
      project={sample.workspace}
      readAt={NOW}
      show={setTask}
      shown={task}
      snapshot={
        shown ? snapshot : { ...snapshot, sections: { ...snapshot.sections, graph: false } }
      }
      view={view}
    />
  );
}

const meta = {
  component: Page,
  decorators: [withDockFrame, withPage, withDock],
  parameters: {
    api: { "GET /api/snapshot": snapshot, "GET /api/tasks/atlas": sample },
    layout: "fullscreen",
  },
  title: "Pages/Sessions/TicketsPageGraph",
} satisfies Meta<typeof Page>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Table: Story = { args: { initial: "table" } };
export const Atlas: Story = { args: { initial: "graph" } };
export const AtlasDark: Story = { ...Atlas, globals: { theme: "dark" } };
export const AtlasOff: Story = { args: { initial: "graph", shown: false } };
export const ExactOwnerReader: Story = {
  args: { initial: "graph", traceAtStart: `blockage:${merge.blockage_key}` },
  play: async ({ canvas, userEvent }) => {
    const owner = (
      await canvas.findAllByRole("link", { name: "PR owner: Invented integration" })
    ).at(-1);
    if (!owner) throw new Error("The shared wait is missing its exact owner link");
    await userEvent.click(owner);
    const panel = await canvas.findByRole("region", { name: "Invented integration" });
    await expect(panel).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect(owner).toHaveFocus();
  },
};
