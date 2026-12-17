import { groupLabel, groupTitle, type ToolGroup, workedBare } from "@overlord/core/chat/fold";
import { IrcNamesContext, recipientOf } from "@overlord/core/chat/ircNames";
import { useNow } from "@overlord/core/now";
import { CircleXIcon, ListTreeIcon } from "lucide-react";
import { memo, use } from "react";
import { Spinner } from "@/components/ui/spinner";
import { EventLine } from "./EventLine";
import { When } from "./Message";
import { Thinking } from "./Thinking";
import { ToolCall } from "./ToolCall";
import { transcriptText } from "./transcript.i18n";

/** A running group's title, its time counting up: only the live group reads the clock, so the rest never redraw. */
function LiveTitle({ group }: { readonly group: ToolGroup }) {
  return groupTitle(group, useNow());
}

type Props = {
  readonly group: ToolGroup;
  /** The group opens its turn: its line ends with the turn's start, which no header above the turn says any more. */
  readonly opens?: boolean;
};

/**
 * Whether a redraw would draw the same: each frame folds a new group object, but a group whose rows are the same row
 * objects (`drawnRows` keeps a persisted entry's row) and whose line reads the same need not render again. On a long
 * conversation this keeps a streamed frame to the live tail.
 */
function same(a: Props, b: Props): boolean {
  const [x, y] = [a.group, b.group];
  return (
    a.opens === b.opens &&
    x.key === y.key &&
    x.live === y.live &&
    x.from === y.from &&
    x.to === y.to &&
    x.rows.length === y.rows.length &&
    x.rows.every((row, i) => row === y.rows[i])
  );
}

/**
 * A run of thinking and tool calls inside the session's turn, folded to one event line: how long it worked and what
 * with, then when the turn started if it `opens` the turn; open, its rows, each still folded on its own.
 */
export const Group = memo(function Group({ group, opens = false }: Props) {
  const finished = groupTitle(group);
  const names = use(IrcNamesContext);
  return (
    <EventLine
      body={
        group.rows.length === 0 ? undefined : (
          <div className="flex flex-col">
            {group.rows.map((row) =>
              row.kind === "thinking" ? (
                // i18n-ignore: open-state key
                <Thinking key={row.key} openKey={`row:${row.key}`} text={row.text} />
              ) : (
                <ToolCall
                  error={row.error}
                  images={row.images}
                  key={row.key}
                  line={row.line}
                  // i18n-ignore: open-state key
                  openKey={`row:${row.key}`}
                  result={row.result}
                  run={row.run}
                  sent={row.sent}
                />
              ),
            )}
          </div>
        )
      }
      detail={groupLabel(group, (to) => recipientOf(to, names))}
      icon={group.live ? <Spinner /> : <ListTreeIcon />}
      // A finished run with no time to give leads with what it did ("Thought · 1 tool call"): a bare "Worked" before it
      // read as one phrase, "Worked Thought".
      lead={group.live ? <LiveTitle group={group} /> : workedBare(group) ? undefined : finished}
      openKey={group.key}
      status={
        group.failed > 0 ? (
          <span className="flex items-center gap-1 text-destructive">
            <CircleXIcon aria-hidden="true" />
            {transcriptText("failedCount", { n: group.failed })}
          </span>
        ) : undefined
      }
      time={opens && group.from !== null ? <When at={group.from} /> : undefined}
    />
  );
}, same);
