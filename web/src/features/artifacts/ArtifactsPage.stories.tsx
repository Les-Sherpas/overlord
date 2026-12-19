import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ComponentProps, useEffect, useState } from "react";
import { fn } from "storybook/test";
import { useDock } from "@/features/dock/DockProvider";
import { withPage } from "../../../.storybook/app";
import { withArtifactFiles } from "../../../.storybook/artifactFiles";
import { DOCK_API, withDock, withDockFrame } from "../../../.storybook/dock";
import { ARTIFACTS_VIEW, ArtifactsPage } from "./ArtifactsPage";
import { ENTRIES, NOW, VIEWS } from "./fixtures";

type Props = ComponentProps<typeof ArtifactsPage>;

/** The page with its view held in state, as the route holds it in the URL. */
function Held(props: Props) {
  const [view, setView] = useState(props.view);
  return <ArtifactsPage {...props} onView={setView} view={view} />;
}

const meta = {
  args: {
    artifactHref: (id) => `/artifacts?artifact=${id}`,
    entries: ENTRIES,
    error: null,
    hrefOf: () => "#",
    now: NOW,
    onView: fn(),
    open: fn(),
    project: "/test/workspace",
    retry: fn(),
    snapshot: snapshotOf(fixture),
    view: ARTIFACTS_VIEW,
  },
  component: ArtifactsPage,
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
  render: (args) => <Held {...args} />,
  title: "Pages/Artifacts/ArtifactsPage",
} satisfies Meta<typeof ArtifactsPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Every kind, newest first: a merged report with its pull request, a document, lavish pages, a diagram, a picture set. */
export const Default: Story = {};

/** The reports alone, from the Kind filter. */
export const Filtered: Story = {
  args: { view: { ...ARTIFACTS_VIEW, filters: { kind: ["report"] } } },
};

/** Grouped by ticket: the main session's own first. */
export const GroupedByTicket: Story = {
  args: { view: { ...ARTIFACTS_VIEW, group: "ticket" } },
};

/** Nothing published yet. */
export const Empty: Story = { args: { entries: [] } };

/** The list could not be read: a fault line with Retry. */
export const ListError: Story = { args: { entries: [], error: "database is locked" } };

/** The page on a phone: Kind, Ticket and the age on the line under each title. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

/** The page in the dark theme. */
export const Dark: Story = { globals: { theme: "dark" } };

/** Opens `id` in the dock, as a click on its row does. */
function OpensInDock({ id, ...props }: Props & { readonly id: string }) {
  const { openArtifact } = useDock();
  useEffect(() => openArtifact(id), [openArtifact, id]);
  return <Held {...props} />;
}

/** A report open in the dock's Artifacts tab beside the table: Project and Session step aside for room. */
export const BesideOpenDock: Story = {
  decorators: [withArtifactFiles, withDockFrame, withDock],
  parameters: { api: { ...DOCK_API, "GET /api/artifacts": VIEWS } },
  render: (args) => <OpensInDock {...args} id="art-r3p0rt01" />,
};
