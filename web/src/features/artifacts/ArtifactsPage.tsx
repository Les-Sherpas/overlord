import type { Snapshot } from "@overlord/api/client/types.gen";
import type { ArtifactEntry } from "@overlord/core/artifacts/entries";
import type { PanelLink } from "@overlord/core/panel/context";
import type { View } from "@overlord/core/table/view";
import { LibraryBigIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { Callout } from "@/components/molecules/Callout";
import { PageHeader } from "@/components/organisms/PageHeader";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { useDataTable } from "@/features/table/useDataTable";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { artifactColumns } from "./columns";

/** The Artifacts page's view with nothing in its URL: every artifact, newest first, ungrouped. */
export const ARTIFACTS_VIEW: View = {
  filters: {},
  group: null,
  q: "",
  sort: [{ desc: true, id: "created" }],
};

/**
 * The Artifacts page: everything the sessions filed for the user (reports, documents, lavish pages, diagrams, picture
 * sets), newest first, filterable by kind, ticket, project and session and groupable by kind or ticket. A row opens its
 * artifact in the right dock's Artifacts tab, so `?artifact=<id>` stays the one link to any of them. A decision the user
 * must take is never an artifact: it is a question.
 */
export function ArtifactsPage({
  snapshot,
  entries,
  error,
  retry,
  project,
  open,
  hrefOf,
  artifactHref,
  now,
  view,
  onView,
}: {
  readonly snapshot: Snapshot;
  readonly entries: readonly ArtifactEntry[];
  /** Why the list could not be read; null when it was. */
  readonly error: string | null;
  readonly retry: () => void;
  readonly project: string;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  /** The page with artifact `id` open in the dock, as a link. */
  readonly artifactHref: (id: string) => string;
  readonly now: number;
  readonly view: View;
  readonly onView: (view: View) => void;
}) {
  const openArtifact = useDockOrNull()?.openArtifact;
  const projectTitles = new Map(snapshot.projects.map((p) => [p.key, p.title]));
  const list = useDataTable<ArtifactEntry>({
    columns: artifactColumns({
      now,
      projectTitle: (key) => projectTitles.get(key) ?? key,
      vocab: snapshot.vocab,
    }),
    defaults: { sort: ARTIFACTS_VIEW.sort },
    empty: {
      description:
        "Reports, documents, pages, diagrams and pictures the sessions publish appear here, the newest on top.",
      icon: <LibraryBigIcon />,
      title: "No artifacts yet",
    },
    groups: [
      { id: "kind", label: "Kind" },
      { id: "ticket", label: "Ticket" },
    ],
    label: "Artifacts",
    name: "artifacts",
    noun: (n) => (n === 1 ? "artifact" : "artifacts"),
    onView,
    rowId: (r) => r.id,
    rowOptions: {
      hint: () => "Show it in the dock",
      link: (r) => ({ follow: () => openArtifact?.(r.id), href: artifactHref(r.id) }),
      name: (r) => r.title,
    },
    rows: entries,
    toolbarOptions: {
      filterInView: true,
      searchLabel: "/ search artifacts",
    },
    view,
  });
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={snapshot.vocab}>
      <div className="flex min-h-full flex-col gap-4 tabular-nums">
        <PageHeader title="Artifacts" toolbar={list.toolbar} />
        {error === null ? null : (
          <Callout title="The artifacts could not be read" tone="fault">
            {error}{" "}
            <Button onClick={retry} size="inline" variant="outline">
              Retry
            </Button>
          </Callout>
        )}
        {list.body}
      </div>
    </WorkspacePage>
  );
}
