/**
 * One section of the settings page: its note, then its parts as bordered lists of rows, a titled part under a small
 * heading, a folded part (a kind of term) behind one line that says its title and its count. A fold opens when a row in
 * it changed.
 */

import {
  type Group,
  MARKETPLACES,
  MCP_SERVERS,
  MIMIC_URL,
  type Part,
  PLUGINS,
  ROLES_SECTION,
  type Shown,
  SKILLS,
} from "@overlord/core/settings/rows";
import { isScheduleRow, isScheduleSwitch, scheduleIdOf } from "@overlord/core/settings/schedules";
import { ChevronRightIcon } from "lucide-react";
import { Fragment, type ReactNode, useState } from "react";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { MarketplacesPane } from "./MarketplacesPane";
import { McpServers } from "./McpServers";
import { MimicCard } from "./MimicCard";
import { PluginsPane } from "./PluginsPane";
import { PART_HEADING, ROW_LIST, Row } from "./Row";
import { type Reveal, RolesPane } from "./roles/RolesPane";
import { ScheduleRow } from "./ScheduleRow";
import { Skills } from "./Skills";

/**
 * Rows in one list: a bordered card unless `nested`, inside a row that already draws one. A schedule is one line with
 * its switch folded in, so its switch row is drawn on its own only when its schedule is not in the list.
 */
export function PartList({
  shown,
  project,
  quietAsk,
  nested = false,
}: {
  readonly shown: readonly Shown[];
  readonly project: string;
  readonly quietAsk: boolean;
  readonly nested?: boolean;
}) {
  const ids = new Set(shown.map(({ row }) => row.id));
  return (
    <ul className={nested ? "flex flex-col divide-y" : ROW_LIST}>
      {shown.map(({ row, label }) => {
        if (isScheduleRow(row)) {
          return <ScheduleRow key={row.id} project={project} row={row} />;
        }
        if (isScheduleSwitch(row) && ids.has(scheduleIdOf(row))) {
          return null;
        }
        return (
          <Row
            key={row.id}
            project={project}
            quietAsk={quietAsk}
            row={row}
            {...(label === undefined ? {} : { label })}
          />
        );
      })}
    </ul>
  );
}

function Count({ n }: { readonly n: number }) {
  return (
    <span className="font-normal text-muted-foreground tabular-nums">
      <span className="sr-only">, </span>
      {n}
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
      <h3 className={`${PART_HEADING} before:text-primary before:content-['#_'_/_'']`}>
        {part.title}
      </h3>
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
        <Count n={part.shown.length} />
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

export function SectionPane({
  group,
  project,
  onSection,
  reveal,
}: {
  readonly group: Group;
  readonly project: string;
  /** Opens another section of the page, by id: a pane's link to the section that manages what it lists. */
  readonly onSection: (id: string) => void;
  /** The last row a search opened, for a pane that draws rows behind its own tabs (Roles). */
  readonly reveal: Reveal | null;
}) {
  if (group.section === ROLES_SECTION) {
    return <RolesPane group={group} onSection={onSection} project={project} reveal={reveal} />;
  }
  return (
    <div className="flex flex-col gap-4">
      {group.note === null ? null : (
        <p className="max-w-[65ch] font-sans text-pretty text-muted-foreground text-sm">
          {group.note}
        </p>
      )}
      {group.section === MCP_SERVERS ? <McpServers /> : null}
      {group.section === SKILLS ? <Skills onSection={onSection} /> : null}
      {group.section === PLUGINS ? <PluginsPane onSection={onSection} project={project} /> : null}
      {group.section === MARKETPLACES ? <MarketplacesPane project={project} /> : null}
      {group.parts.map((part) => (
        <Fragment key={part.title ?? ""}>
          <PartView part={part} project={project} quietAsk={group.allAsk} />
          {holdsMimic(part) ? <MimicCard project={project} /> : null}
        </Fragment>
      ))}
    </div>
  );
}
