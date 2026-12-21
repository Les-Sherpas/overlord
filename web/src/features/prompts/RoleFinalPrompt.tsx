import type { GeneratedV1, Profile } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { roleAssemblyQuery } from "@overlord/api/prompts/finalPrompt";
import { GENERATED, rolePromptView } from "@overlord/core/prompts/finalPrompt";
import { useQuery } from "@tanstack/react-query";
import { RotateCwIcon } from "lucide-react";
import { useEffect, useMemo, useRef } from "react";
import { Button } from "@/components/atoms/Button";
import { CopyButton } from "@/components/molecules/CopyButton";
import {
  META,
  PromptPieceList,
  piecesWithTools,
  SizeLine,
  SourceFilter,
  ToolsLayer,
  useFilteredPieces,
} from "./PromptPieces";

/** One ask to scroll to a generated text: `seq` tells two asks for the same text apart. */
export type ReadRequest = { readonly what: GeneratedV1; readonly seq: number };

/**
 * A role's Final prompt, as a preview: what a session of role `roleId` reads of Overlord's texts, rendered for a
 * stand-in session, every piece under the part, block, rule or server text it comes from; Overlord's own (the fixed
 * section, the peers text, its MCP instructions and tools) marked as generated. omp's own blocks (base prompt, skills,
 * the repo's AGENTS.md, other servers) depend on the session and its directory: a live session's prompt tab shows them.
 * Self-contained, so Settings → Roles mounts it as the role's Final prompt tab. `reveal` scrolls to one of Overlord's
 * texts once the prompt is read (the Tools layer opened): once for each new `seq`, never again when the prompt is read
 * anew, so a refetch leaves the reader where they are.
 */
export function RoleFinalPrompt({
  project,
  roleId,
  reveal,
}: {
  readonly project: string;
  readonly roleId: Profile;
  readonly reveal?: ReadRequest | null;
}) {
  const read = useQuery(roleAssemblyQuery(project, roleId));
  const view = useMemo(
    () => (read.data === undefined ? null : rolePromptView(read.data)),
    [read.data],
  );
  const root = useRef<HTMLElement>(null);
  const revealed = useRef<number | null>(null);
  useEffect(() => {
    if (
      reveal === undefined ||
      reveal === null ||
      view === null ||
      revealed.current === reveal.seq
    ) {
      return;
    }
    revealed.current = reveal.seq;
    const key = view.generated[reveal.what];
    let target: Element | null = null;
    if (reveal.what === "tools") {
      target = root.current?.querySelector("details[data-layer='tools']") ?? null;
      if (target instanceof HTMLDetailsElement) {
        target.open = true;
      }
    } else if (key !== undefined) {
      target = root.current?.querySelector(`[data-piece="${key}"]`) ?? null;
    }
    target?.scrollIntoView({ block: "start" });
  }, [reveal, view]);
  const all = piecesWithTools(view);
  const { filter, shown } = useFilteredPieces(all);
  if (view === null) {
    return read.isError ? (
      <div className="flex flex-col items-start gap-2 px-3 py-2 text-sm">
        <p>
          Couldn't read the {roleId} role's prompt: {messageOf(read.error)}
        </p>
        <Button onClick={() => void read.refetch()} size="dense" variant="outline">
          <RotateCwIcon aria-hidden="true" />
          Read again
        </Button>
      </div>
    ) : (
      <p className={`${META} px-3 py-2`}>Reading the {roleId} role's prompt…</p>
    );
  }
  const shownSet = new Set(shown);
  return (
    <section
      aria-label={`Final prompt of the ${roleId} role`}
      className="flex min-w-0 flex-col"
      ref={root}
    >
      <div className="flex flex-col gap-2 border-b border-border px-3 py-2">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <span className={META}>Preview · Overlord's part, for a stand-in session</span>
          <SizeLine text={view.text} />
          <span className="ml-auto">
            <CopyButton label={`the ${roleId} role's prompt`} size="dense" text={view.text}>
              Copy
            </CopyButton>
          </span>
        </div>
        <p className={META}>
          omp reads its base prompt, skills, the repo's AGENTS.md and other MCP servers' text before
          this: they depend on the session, so a live session's prompt tab shows them.
        </p>
        <SourceFilter filter={filter} pieces={all} />
      </div>
      <PromptPieceList pieces={view.pieces.filter((piece) => shownSet.has(piece))} />
      <ToolsLayer
        note={GENERATED}
        title="Tools"
        tools={view.tools.filter((piece) => shownSet.has(piece))}
      />
    </section>
  );
}
