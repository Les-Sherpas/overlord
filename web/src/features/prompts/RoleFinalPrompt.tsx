import type { Profile } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { roleAssemblyQuery } from "@overlord/api/prompts/finalPrompt";
import { rolePromptView } from "@overlord/core/prompts/finalPrompt";
import { useQuery } from "@tanstack/react-query";
import { RotateCwIcon } from "lucide-react";
import { useMemo } from "react";
import { Button } from "@/components/ui/button";
import {
  CopyButton,
  META,
  PromptPieceList,
  SizeLine,
  SourceFilter,
  useFilteredPieces,
} from "./PromptPieces";

/**
 * A role's Final prompt, as a preview: what a session of role `profile` reads of Overlord's prompt, rendered for a stand-in
 * session, every piece under the part, block or rule it comes from. omp's own blocks (base prompt, skills, the repo's
 * AGENTS.md, MCP instructions, tools) depend on the session and its directory: a live session's prompt tab shows them.
 * Self-contained, so Settings → Roles mounts it as the role's Final prompt tab.
 */
export function RoleFinalPrompt({
  project,
  profile,
}: {
  readonly project: string;
  readonly profile: Profile;
}) {
  const read = useQuery(roleAssemblyQuery(project, profile));
  const view = useMemo(
    () => (read.data === undefined ? null : rolePromptView(read.data)),
    [read.data],
  );
  const { filter, shown } = useFilteredPieces(view?.pieces ?? []);
  if (view === null) {
    return read.isError ? (
      <div className="flex flex-col items-start gap-2 px-3 py-2 text-sm">
        <p>
          Couldn't read the {profile} role's prompt: {messageOf(read.error)}
        </p>
        <Button onClick={() => void read.refetch()} size="sm" variant="outline">
          <RotateCwIcon aria-hidden="true" />
          Read again
        </Button>
      </div>
    ) : (
      <p className={`${META} px-3 py-2`}>Reading the {profile} role's prompt…</p>
    );
  }
  return (
    <section aria-label={`Final prompt of the ${profile} role`} className="flex min-w-0 flex-col">
      <div className="flex flex-col gap-2 border-b border-border px-3 py-2">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <span className={META}>Preview · Overlord's part, for a stand-in session</span>
          <SizeLine text={view.text} />
          <span className="ml-auto">
            <CopyButton text={view.text} what={`The ${profile} role's prompt`} />
          </span>
        </div>
        <p className={META}>
          omp reads its base prompt, skills, the repo's AGENTS.md, MCP instructions and tools before
          this: they depend on the session, so a live session's prompt tab shows them.
        </p>
        <SourceFilter filter={filter} pieces={view.pieces} />
      </div>
      <PromptPieceList pieces={shown} />
    </section>
  );
}
