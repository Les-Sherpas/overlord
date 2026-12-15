import { artifactsQuery } from "@overlord/api/artifacts/api";
import type { PinView } from "@overlord/api/client/types.gen";
import { artifactOfPin } from "@overlord/core/artifacts/pins";
import { shownRows } from "@overlord/core/brief/noteView";
import { type ShownKind, usePinFilter } from "@overlord/core/brief/usePinFilter";
import type { OpenParam } from "@overlord/core/files/search";
import { agoPast } from "@overlord/core/time";
import { useQuery } from "@tanstack/react-query";
import { FileTextIcon, LayoutPanelTopIcon, type LucideIcon, PinIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { ROW_FOCUS } from "@/components/panel/Section";
import { AnimatedItem, AnimatedList, useListMotion } from "@/components/ui/animated-list";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useDock } from "@/features/dock/DockProvider";
import { isOneOf } from "@/lib/oneOf";
import { EMPTY, LIST, MarkDone } from "./MarkDone";
import { NoteRow } from "./Note";

const SHOWN_KINDS: readonly ShownKind[] = ["all", "note", "doc"];

/** A pin's kind as its row shows it: the icon heading the row, and the word it is read as. */
const KINDS: Readonly<
  Record<
    PinView["kind"],
    { readonly icon: LucideIcon; readonly one: string; readonly many: string }
  >
> = {
  doc: { icon: FileTextIcon, many: "Documents", one: "Document" },
  note: { icon: PinIcon, many: "Notes", one: "Note" },
};

/** A row's meta line: 11px muted text, its parts parted by a dot. */
const META = "flex flex-wrap items-center gap-1.5 text-2xs text-muted-foreground";

/** A document's or artifact's card: the same border and radius as a note's, so the stack reads as one kind of thing. */
const DOC_CARD = "rounded-lg border border-border bg-card p-2";

/** The icon heading a row, and its kind's word for a screen reader: the first word it says of the row ("Note: …"). */
function KindIcon({ kind }: { readonly kind: PinView["kind"] }) {
  const { icon: Icon, one } = KINDS[kind];
  return (
    <>
      <Icon aria-hidden="true" className="mt-0.5 size-4 shrink-0 text-subtle-foreground" />
      <span className="sr-only">{one}: </span>
    </>
  );
}

/** A row's meta line, opened by its kind's word, which `KindIcon` already says to a screen reader. */
function Meta({
  kind,
  children,
}: {
  readonly kind: PinView["kind"];
  readonly children?: ReactNode;
}) {
  return (
    <p className={META}>
      <span aria-hidden="true">{KINDS[kind].one}</span>
      {children === undefined ? null : (
        <>
          <span aria-hidden="true">·</span>
          {children}
        </>
      )}
    </p>
  );
}

/**
 * A document: its icon, title, file name (the whole path on hover) and when it was pinned; the row opens the file in the
 * file panel beside the chat.
 */
function DocRow({
  pin,
  now,
  onFile,
}: {
  readonly pin: PinView;
  readonly now: number;
  readonly onFile: (open: OpenParam) => void;
}) {
  const path = pin.path;
  const body = (
    <>
      <KindIcon kind="doc" />
      <span className="flex min-w-0 flex-1 flex-col gap-1">
        <span className="text-sm font-medium break-words">{pin.title}</span>
        {path === null ? null : (
          <span className="truncate font-mono text-2xs text-muted-foreground" title={path}>
            {path.split("/").at(-1)}
          </span>
        )}
        <Meta kind="doc">
          <span className="tabular-nums">pinned {agoPast(pin.created, now)}</span>
        </Meta>
      </span>
    </>
  );
  return (
    <AnimatedItem as="li" className="py-1" itemKey={String(pin.id)}>
      <div className={`flex items-start gap-2 ${DOC_CARD}`}>
        {path === null ? (
          <div className="flex min-w-0 flex-1 gap-2">{body}</div>
        ) : (
          <button
            className={`-m-1 flex min-w-0 flex-1 gap-2 p-1 text-left hover:bg-muted ${ROW_FOCUS}`}
            onClick={() => onFile({ file: path, line: null })}
            type="button"
          >
            {body}
          </button>
        )}
        <MarkDone pin={pin} />
      </div>
    </AnimatedItem>
  );
}

/**
 * A published artifact (spec §2): its title, its state and when it was pinned; the row opens it in the dock's Artifacts
 * tab, beside the Brief. Ending the artifact closes the pin; its check ends the pin alone.
 */
function ArtifactRow({
  pin,
  now,
  id,
}: {
  readonly pin: PinView;
  readonly now: number;
  readonly id: string;
}) {
  const { openArtifact, project } = useDock();
  const artifacts = useQuery(artifactsQuery(project)).data;
  const artifact = artifacts?.find((a) => a.id === id);
  return (
    <AnimatedItem as="li" className="py-1" itemKey={String(pin.id)}>
      <div className={`flex items-start gap-2 ${DOC_CARD}`}>
        <button
          className={`-m-1 flex min-w-0 flex-1 gap-2 p-1 text-left hover:bg-muted ${ROW_FOCUS}`}
          onClick={() => openArtifact(id)}
          type="button"
        >
          <LayoutPanelTopIcon
            aria-hidden="true"
            className="mt-0.5 size-4 shrink-0 text-subtle-foreground"
          />
          <span className="sr-only">Artifact: </span>
          <span className="flex min-w-0 flex-1 flex-col gap-1">
            <span className="text-sm font-medium break-words">{pin.title}</span>
            <span className={META}>
              <span aria-hidden="true">Artifact</span>
              {artifacts === undefined ? null : (
                <>
                  <span aria-hidden="true">·</span>
                  <span>{artifact === undefined ? "no longer available" : artifact.state}</span>
                </>
              )}
              <span aria-hidden="true">·</span>
              <span className="tabular-nums">pinned {agoPast(pin.created, now)}</span>
            </span>
          </span>
        </button>
        <MarkDone pin={pin} />
      </div>
    </AnimatedItem>
  );
}

/**
 * Keep in mind: every open pin in one list, the most urgent first, each headed by its kind's icon. While
 * both kinds are pinned, a one-line filter narrows the list to one; it falls back to every pin once its kind runs out. A
 * note says how it ends; a document opens in the Files tab and a published artifact in the Artifacts tab. A row's check ends the pin now (a document's file stays).
 */
export function Pinned({
  pins,
  now,
  onFile,
  sweeping = false,
}: {
  readonly pins: readonly PinView[];
  readonly now: number;
  readonly onFile: (open: OpenParam) => void;
  /** The sweeper is going through the notes: each card takes its turn lighting up, top to bottom. */
  readonly sweeping?: boolean;
}) {
  const { both, count, pick, rows, shown } = usePinFilter(pins);
  const motion = useListMotion();
  const [all, setAll] = useState(false);
  const visible = shownRows(rows, all);
  if (pins.length === 0) {
    return (
      <p className={EMPTY}>
        Nothing to keep in mind. Notes and documents pinned for you appear here, the most urgent on
        top.
      </p>
    );
  }
  return (
    <>
      {both ? (
        <ToggleGroup
          aria-label="Show"
          className="py-1"
          onValueChange={(next) => pick(isOneOf(SHOWN_KINDS, next[0]) ? next[0] : "all")}
          size="sm"
          spacing={1}
          value={[shown]}
          variant="outline"
        >
          <ToggleGroupItem className="text-xs" value="all">
            All <span className="tabular-nums">{pins.length}</span>
          </ToggleGroupItem>
          {(["note", "doc"] as const).map((kind) => {
            const { icon: Icon, many } = KINDS[kind];
            return (
              <ToggleGroupItem className="text-xs" key={kind} value={kind}>
                <Icon aria-hidden="true" data-icon="inline-start" />
                {many} <span className="tabular-nums">{count[kind]}</span>
              </ToggleGroupItem>
            );
          })}
        </ToggleGroup>
      ) : null}
      <AnimatedList as="ul" className={LIST} data-sweeping={sweeping} motion={motion}>
        {visible.map((pin) => {
          const artifact = artifactOfPin(pin);
          if (artifact !== null) {
            return <ArtifactRow id={artifact} key={pin.id} now={now} pin={pin} />;
          }
          return pin.kind === "doc" ? (
            <DocRow key={pin.id} now={now} onFile={onFile} pin={pin} />
          ) : (
            <NoteRow key={pin.id} now={now} pin={pin} />
          );
        })}
      </AnimatedList>
      {visible.length < rows.length ? (
        <Button
          className="w-full text-muted-foreground"
          onClick={() => setAll(true)}
          size="sm"
          variant="ghost"
        >
          Show {rows.length - visible.length} more
        </Button>
      ) : null}
    </>
  );
}
