import snapshotFixture from "@overlord/api/testing/fixtures/snapshot.json";
import atlasFixture from "@overlord/api/testing/fixtures/task-atlas.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { fn } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { withDock, withDockFrame } from "../../../.storybook/dock";
import type { TasksMode } from "./graph/graphStore";
import { TICKETS_VIEW, TicketsPage } from "./TicketsPage";

const sample = atlasFixture.shared;
const snapshot = snapshotOf({
  ...snapshotFixture,
  sections: { ...snapshotFixture.sections, graph: true },
});
const NOW = Date.parse(sample.as_of);

function Page({
  initial,
  shown = true,
}: {
  readonly initial: TasksMode;
  readonly shown?: boolean;
}) {
  const [mode, setMode] = useState(initial);
  const [view, setView] = useState(TICKETS_VIEW);
  const [task, setTask] = useState<string | null>(null);
  const [trace, setTrace] = useState<string>();
  return (
    <TicketsPage
      atlas={{ owner: "synthetic", trace, onTrace: setTrace }}
      hrefOf={() => "#"}
      hrefOfTicket={() => "#"}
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
  title: "Pages/Sessions/DependencyAtlas",
} satisfies Meta<typeof Page>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Table: Story = { args: { initial: "table" } };
export const Atlas: Story = { args: { initial: "graph" } };
export const AtlasDark: Story = { ...Atlas, globals: { theme: "dark" } };
export const AtlasOff: Story = { args: { initial: "graph", shown: false } };
