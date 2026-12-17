import { sessionStatusQuery } from "@overlord/api/chat/query";
import { messageOf } from "@overlord/api/errors";
import { sessionSystemPromptQuery } from "@overlord/api/prompts/finalPrompt";
import { promptRoleOf, sessionPromptView } from "@overlord/core/prompts/finalPrompt";
import { useQuery } from "@tanstack/react-query";
import { InfoIcon, RotateCwIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { DockFullScreen } from "@/features/dock/DockFullScreen";
import { useDock } from "@/features/dock/DockProvider";
import { isOneOf } from "@/lib/oneOf";
import {
  CopyButton,
  META,
  PromptPieceList,
  piecesWithTools,
  SizeLine,
  SourceFilter,
  ToolsLayer,
  useFilteredPieces,
} from "./PromptPieces";
import { promptsText } from "./prompts.i18n";
import { RoleFinalPrompt } from "./RoleFinalPrompt";

const SHOWN = ["exact", "role"] as const;
type Shown = (typeof SHOWN)[number];

/** The exact prompt `session`'s agent holds, every piece under T0's label. */
function ExactPrompt({ project, session }: { readonly project: string; readonly session: string }) {
  const read = useQuery(sessionSystemPromptQuery(project, session));
  const view = read.data === undefined ? null : sessionPromptView(read.data);
  const pieces = piecesWithTools(view);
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
      {promptsText("readAgain")}
    </Button>
  );
  if (view === null) {
    return read.isError ? (
      <div className="flex flex-col items-start gap-2 px-3 py-2 text-sm">
        <p>{promptsText("readSessionFailed", { error: messageOf(read.error), session })}</p>
        {again}
      </div>
    ) : (
      <p className={`${META} px-3 py-2`}>{promptsText("readingSession", { session })}</p>
    );
  }
  const shownSet = new Set(shown);
  return (
    <>
      <div className="flex flex-col gap-2 border-b border-border px-3 py-2">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <span className={META}>
            {promptsText(view.labelledByOmp ? "exactLabelled" : "exactUnlabelled")}
          </span>
          <SizeLine text={view.text} />
          <span className="ml-auto flex items-center gap-1">
            {again}
            <CopyButton text={view.text} what={promptsText("sessionPrompt", { session })} />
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
      <ToolsLayer
        title={promptsText("toolsOffered")}
        tools={view.tools.filter((piece) => shownSet.has(piece))}
      />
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
            aria-label={promptsText("promptToShow")}
            onValueChange={(next) => setShowing(isOneOf(SHOWN, next[0]) ? next[0] : showing)}
            size="sm"
            spacing={1}
            value={[showing]}
            variant="outline"
          >
            <ToggleGroupItem className="text-xs" value="exact">
              {promptsText("live", { session })}
            </ToggleGroupItem>
            <ToggleGroupItem className="text-xs" value="role">
              {promptsText("roleNow", { role })}
            </ToggleGroupItem>
          </ToggleGroup>
        )}
        <span className="ml-auto">
          <DockFullScreen />
        </span>
      </div>
      {showing === "role" && role !== null ? (
        <RoleFinalPrompt roleId={role} project={project} />
      ) : (
        <ExactPrompt project={project} session={session} />
      )}
    </div>
  );
}
