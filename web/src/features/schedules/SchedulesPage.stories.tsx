import type { Snapshot } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { fn } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { SCHEDULES_VIEW, SchedulesPage } from "./SchedulesPage";

const NOW = 1_800_000_020_000;

/** The page with its view held in state, as the route holds it in the URL. */
function Page({ snapshot }: { readonly snapshot: Snapshot }) {
  const [view, setView] = useState(SCHEDULES_VIEW);
  return (
    <SchedulesPage
      hrefOf={() => "#"}
      now={NOW}
      onView={setView}
      open={fn()}
      project="/test/workspace"
      snapshot={snapshot}
      view={view}
    />
  );
}

const meta = {
  args: { snapshot: snapshotOf(fixture) },
  component: Page,
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
  title: "Features/Schedules/SchedulesPage",
} satisfies Meta<typeof Page>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
