/**
 * One section of the settings page: its note, then its parts as bordered lists of rows, a titled part under a small
 * heading, a folded part (a kind of term) behind one line that says its title and its count. A fold opens when a row in
 * it changed.
 */

import {
  type Group,
  INTEGRATIONS,
  MIMIC_URL,
  OVERRIDES_PART,
  type Part,
  ROLES_SECTION,
} from "@overlord/core/settings/rows";
import { ChevronRightIcon } from "lucide-react";
import { Fragment, type ReactNode, useState } from "react";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/atoms/Collapsible";
import { SectionHeading } from "@/components/atoms/SectionHeading";
import { MarketplacesPane } from "./MarketplacesPane";
import { McpServers } from "./McpServers";
import { MimicCard } from "./MimicCard";
import { PartList } from "./PartList";
import { PluginsPane } from "./PluginsPane";
import { type Reveal, RolesPane } from "./roles/RolesPane";
import { Skills } from "./Skills";

function Count({ count }: { readonly count: number }) {
  return (
    <span className="font-normal text-muted-foreground tabular-nums">
      <span className="sr-only">, </span>
      {count}
    </span>
  );
}

function PartView({
  part,
  project,
  quietAsk,
}: {
  readonly part: Part;
  readonly project: string;
  readonly quietAsk: boolean;
}) {
  const list = <PartList project={project} quietAsk={quietAsk} shown={part.shown} />;
  if (part.title === null) {
    return list;
  }
  if (part.fold) {
    return <Fold changed={part.shown.some(({ row }) => row.changed)} list={list} part={part} />;
  }
  // Only a closed fold says how many rows it hides; an open heading's rows are there to count.
  return (
    <div className="flex flex-col gap-1.5">
      <SectionHeading marker size="2xs" tracking="wide">
        {part.title}
      </SectionHeading>
      {list}
    </div>
  );
}

/**
 * A folded part: one line with its title and count that opens on its rows. It opens when one of its rows changes and
 * closes when none has changed any more, the user's own clicks holding in between; the browser's find opens it too.
 */
function Fold({
  part,
  changed,
  list,
}: {
  readonly part: Part;
  readonly changed: boolean;
  readonly list: ReactNode;
}) {
  const [open, setOpen] = useState(changed);
  const [was, setWas] = useState(changed);
  if (was !== changed) {
    setWas(changed);
    setOpen(changed);
  }
  return (
    <Collapsible onOpenChange={setOpen} open={open}>
      <CollapsibleTrigger className="group flex w-full cursor-pointer items-center gap-2 rounded-md border bg-card px-4 py-3 text-left text-sm hover:bg-muted pointer-coarse:min-h-11">
        <ChevronRightIcon
          aria-hidden="true"
          className="size-4 shrink-0 text-muted-foreground transition-transform duration-150 group-data-panel-open:rotate-90"
        />
        <span className="min-w-0 truncate font-medium">{part.title}</span>
        <Count count={part.shown.length} />
      </CollapsibleTrigger>
      <CollapsibleContent hiddenUntilFound={true}>
        <div className="pt-2">{list}</div>
      </CollapsibleContent>
    </Collapsible>
  );
}

/** Whether the part holds Mimic's address row: Mimic's card follows it. */
function holdsMimic(part: Part): boolean {
  return part.shown.some(({ row }) => row.id === MIMIC_URL);
}

const MARKETPLACES = "marketplaces";

/** A subsection the page draws itself inside a section, under a small heading like a part's. */
function Drawn({
  title,
  children,
  revealId,
}: {
  readonly title: string;
  readonly children: ReactNode;
  readonly revealId?: string;
}) {
  return (
    <section aria-label={title} className="flex flex-col gap-2">
      <SectionHeading
        data-setting={revealId}
        marker
        size="2xs"
        tabIndex={revealId === undefined ? undefined : -1}
        tracking="wide"
      >
        {title}
      </SectionHeading>
      {children}
    </section>
  );
}

export function SectionPane({
  group,
  project,
  onOpenAt,
  onSection,
  reveal,
}: {
  readonly group: Group;
  readonly project: string;
  readonly onOpenAt: (section: string, row: string) => void;
  /** Opens another section of the page, by id: a pane's link to the section that manages what it lists. */
  readonly onSection: (id: string) => void;
  /** The last row a search opened, for a pane that draws rows behind its own tabs (Roles). */
  readonly reveal: Reveal | null;
}) {
  const openMarketplaces = (section: string) => onOpenAt(section, MARKETPLACES);
  // The roles' own rows (access, overrides to fix) are RolesPane's; the other titled parts are plain lists.
  const parts =
    group.section === ROLES_SECTION
      ? group.parts.filter((p) => p.title !== null && p.title !== OVERRIDES_PART)
      : group.parts;
  return (
    <div className="flex flex-col gap-4">
      {group.section === ROLES_SECTION ? (
        <RolesPane group={group} onSection={onSection} project={project} reveal={reveal} />
      ) : null}
      {group.note === null ? null : (
        <p className="max-w-measure font-sans text-pretty text-muted-foreground text-sm">
          {group.note}
        </p>
      )}
      {parts.map((part) => (
        <Fragment key={part.title ?? ""}>
          <PartView part={part} project={project} quietAsk={group.allAsk} />
          {holdsMimic(part) ? <MimicCard project={project} /> : null}
        </Fragment>
      ))}
      {group.section === INTEGRATIONS ? (
        <>
          <Drawn title="MCP servers">
            <McpServers />
          </Drawn>
          <Drawn title="Skills">
            <Skills onSection={openMarketplaces} />
          </Drawn>
          <PluginsPane onSection={openMarketplaces} project={project} />
          <Drawn revealId={MARKETPLACES} title="Marketplaces">
            <MarketplacesPane project={project} />
          </Drawn>
        </>
      ) : null}
    </div>
  );
}
