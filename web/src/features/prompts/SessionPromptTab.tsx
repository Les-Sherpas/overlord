import { sessionStatusQuery } from "@overlord/api/chat/query";
import { messageOf } from "@overlord/api/errors";
import { sessionSystemPromptQuery } from "@overlord/api/prompts/finalPrompt";
import {
  type PromptPiece,
  promptRoleOf,
  sessionPromptView,
} from "@overlord/core/prompts/finalPrompt";
import { useQuery } from "@tanstack/react-query";
import { InfoIcon, RotateCwIcon } from "lucide-react";
import { useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { DockFullScreen } from "@/features/dock/DockFullScreen";
import { useDock } from "@/features/dock/DockProvider";
import {
  CopyButton,
  META,
  PromptPieceList,
  SizeLine,
  SourceFilter,
  useFilteredPieces,
} from "./PromptPieces";
import { RoleFinalPrompt } from "./RoleFinalPrompt";

type Shown = "exact" | "role";

/** The tools the model is offered, folded under one line: there are dozens, and each is one piece. */
function ToolsLayer({ tools }: { readonly tools: readonly PromptPiece[] }) {
  if (tools.length === 0) {
    return null;
  }
  return (
    <details className="border-t border-border">
      <summary className="cursor-pointer px-3 py-2 text-xs font-medium text-muted-foreground hover:text-foreground">
        Tools offered · <span className="tabular-nums">{tools.length}</span>
      </summary>
      <PromptPieceList pieces={tools} />
    </details>
  );
}

/** The exact prompt `session`'s agent holds, every piece under T0's label. */
function ExactPrompt({ project, session }: { readonly project: string; readonly session: string }) {
  const read = useQuery(sessionSystemPromptQuery(project, session));
  const view = useMemo(
    () => (read.data === undefined ? null : sessionPromptView(read.data)),
    [read.data],
  );
  const pieces = useMemo(() => [...(view?.pieces ?? []), ...(view?.tools ?? [])], [view]);
  const { filter, shown } = useFilteredPieces(pieces);
  const again = (
    <Button
      className="text-muted-foreground"
      disabled={read.isFetching}
      onClick={() => void read.refetch()}
      size="sm"
      variant="outline"
    >
      <RotateCwIcon aria-hidden="true" />
      Read again
    </Button>
  );
  if (view === null) {
    return read.isError ? (
      <div className="flex flex-col items-start gap-2 px-3 py-2 text-sm">
        <p>
          Couldn't read {session}'s prompt: {messageOf(read.error)}
        </p>
        {again}
      </div>
    ) : (
      <p className={`${META} px-3 py-2`}>Reading {session}'s prompt…</p>
    );
  }
  const shownSet = new Set(shown);
  return (
    <>
      <div className="flex flex-col gap-2 border-b border-border px-3 py-2">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <span className={META}>
            {view.labelledByOmp
              ? "Exact, as omp holds it · labelled by omp"
              : "Exact, as omp holds it · only Overlord's texts are labelled"}
          </span>
          <SizeLine text={view.text} />
          <span className="ml-auto flex items-center gap-1">
            {again}
            <CopyButton text={view.text} what={`${session}'s prompt`} />
          </span>
        </div>
        {view.problems.length === 0 ? null : (
          <ul className={`${META} flex flex-col gap-0.5`}>
            {view.problems.map((problem) => (
              <li className="flex gap-1.5" key={problem}>
                <InfoIcon aria-hidden="true" className="mt-0.5 size-3 shrink-0" />
                {problem}
              </li>
            ))}
          </ul>
        )}
        <SourceFilter filter={filter} pieces={pieces} />
      </div>
      <PromptPieceList pieces={view.pieces.filter((piece) => shownSet.has(piece))} />
      <ToolsLayer tools={view.tools.filter((piece) => shownSet.has(piece))} />
    </>
  );
}

/**
 * A live session's Prompt tab in the dock: the exact system prompt its agent holds (`GET /api/sessions/{id}/system-prompt`),
 * every piece under its source, and beside it the preview of its role's prompt, to see what a fresh session of the
 * role would read now.
 */
export function SessionPromptTab({ session }: { readonly session: string }) {
  const { project } = useDock();
  const status = useQuery(sessionStatusQuery(session, project));
  const role = status.data == null ? null : promptRoleOf(status.data.profile);
  const [showing, setShowing] = useState<Shown>("exact");
  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
      <div className="flex items-center gap-2 px-3 pt-2">
        {role === null ? null : (
          <ToggleGroup
            aria-label="Prompt to show"
            onValueChange={(next) => setShowing((next[0] as Shown | undefined) ?? showing)}
            size="sm"
            spacing={1}
            value={[showing]}
            variant="outline"
          >
            <ToggleGroupItem className="text-xs" value="exact">
              {session}, live
            </ToggleGroupItem>
            <ToggleGroupItem className="text-xs" value="role">
              The {role} role now
            </ToggleGroupItem>
          </ToggleGroup>
        )}
        <span className="ml-auto">
          <DockFullScreen />
        </span>
      </div>
      {showing === "role" && role !== null ? (
        <RoleFinalPrompt profile={role} project={project} />
      ) : (
        <ExactPrompt project={project} session={session} />
      )}
    </div>
  );
}
