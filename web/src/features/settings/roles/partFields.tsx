/** Pieces every field of a part editor shares: who a save reaches, the field's save flow, and the notes above it. */
import type { PartV1, Profile } from "@overlord/api/client/types.gen";
import type { PartEdit, PromptChange, PromptWritten } from "@overlord/api/prompts/roles";
import { type DraftField, useDraft } from "@overlord/core/prompts/drafts";
import { usePromptSave } from "@overlord/core/prompts/promptSave";
import { editWords, namedRoles, problemText } from "@overlord/core/prompts/roles";
import { useId } from "react";
import { Button } from "@/components/atoms/Button";
import { Callout } from "@/components/molecules/Callout";
import { ConfirmChange } from "./ConfirmChange";
import { sessionsWord } from "./sessionsWord";

/** Who a part's save reaches, as its editor says it before the save: the roles reading it and their sessions. */
export type Readers = {
  readonly shared: boolean;
  readonly roles: readonly Profile[];
  readonly sessions: number;
  readonly titles: Readonly<Partial<Record<Profile, string>>>;
  /** The role the part is opened in and its fork of the part, when one can take a copy of its own; null otherwise. */
  readonly fork: { readonly role: Profile; readonly start: () => void } | null;
};

export const FIELD =
  "field-sizing-content min-h-20 max-h-[50dvh] font-mono text-xs leading-relaxed";

/**
 * The panel a shared part's editor keeps above Save while its text is unsaved: the roles and sessions saving changes it
 * for, and, opened in a role, the fork that changes it for that role alone.
 */
export function SharedPanel({ readers }: { readonly readers: Readers }) {
  if (!readers.shared) {
    return null;
  }
  const n = readers.roles.length;
  const role =
    readers.fork === null ? null : (readers.titles[readers.fork.role] ?? readers.fork.role);
  return (
    <section
      aria-label="This part is shared"
      className="flex flex-col gap-1.5 rounded-md border bg-muted/40 px-3 py-2"
    >
      <p className="text-pretty text-xs">
        This part is shared: saving changes it for {n === 1 ? "1 role" : `${n} roles`} (
        {namedRoles(readers.roles, readers.titles)}) and their {sessionsWord(readers.sessions)}. You
        confirm who it reaches before it is saved.
      </p>
      {readers.fork === null || role === null ? null : (
        <p className="flex flex-wrap items-center gap-x-2 text-muted-foreground text-xs">
          Change it only for {role} instead?
          <Button onClick={readers.fork.start} size="inline" variant="outline">
            Fork for {role}
          </Button>
        </p>
      )}
    </section>
  );
}

/**
 * Said over a draft whose text was saved since it was opened (another tab, another editor): the text now, and the two
 * ways on. Saving stays off until one is taken, since the draft would put back the text it was typed over.
 */
export function DraftMoved({
  current,
  onReapply,
  onDrop,
}: {
  readonly current: string;
  readonly onReapply: () => void;
  readonly onDrop: () => void;
}) {
  return (
    <Callout className="max-w-none" title="Changed since you opened it" tone="fault">
      <p>
        This text was saved elsewhere (another tab, or someone else) since you started editing it,
        and saving yours would replace it. It reads now:
      </p>
      <pre className="my-1.5 max-h-48 overflow-auto whitespace-pre-wrap rounded-md border bg-muted p-2 font-mono text-foreground text-xs leading-relaxed">
        {current.trim() === "" ? "(empty)" : current.trim()}
      </pre>
      <div className="flex flex-wrap gap-2">
        <Button onClick={onReapply} size="dense" variant="outline">
          Reapply my edit
        </Button>
        <Button onClick={onDrop} size="dense" variant="ghost">
          Drop my edit
        </Button>
      </div>
    </Callout>
  );
}

/** One field's save: its flow, its refusal said at the field, and the confirm it opens. */
export function useField({
  project,
  part,
  readers,
  onSaved,
  run = (save) => void save(),
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly readers: Readers;
  readonly onSaved?: (written: PromptWritten, change: PromptChange) => void;
  readonly run?: (save: () => Promise<void>) => void;
}) {
  const flow = usePromptSave({ confirmed: readers.shared, onSaved, project });
  const errorId = useId();
  const said = [
    ...flow.refused.map((p) => problemText(p, readers.titles)),
    ...(flow.error === null ? [] : [flow.error]),
  ];
  const problem =
    said.length === 0 ? null : (
      <Callout className="max-w-none" id={errorId} title="Not saved" tone="fault">
        {said.length === 1 ? (
          said[0]
        ) : (
          <ul className="flex flex-col gap-1">
            {said.map((s) => (
              <li key={s}>{s}</li>
            ))}
          </ul>
        )}
      </Callout>
    );
  const dialog = (
    <ConfirmChange
      busy={flow.busy}
      onCancel={flow.cancel}
      onConfirm={(note) => run(() => flow.confirm(note))}
      pending={flow.pending}
      titles={readers.titles}
      words={(p) => editWords(part.title, p.blast.roles.length)}
    />
  );
  const save = (edit: PartEdit) =>
    run(() => flow.save({ change: edit, on: "part", part: part.id }));
  /** Saves a draft over the part as overlordd reads it now; `edit` answers null when the draft's base moved. */
  const saveDraft = (edit: (now: PartV1) => PartEdit | null) =>
    run(() => flow.saveDraft(part.id, edit));
  return {
    dialog,
    errorId: said.length === 0 ? undefined : errorId,
    flow,
    problem,
    save,
    saveDraft,
  };
}

/** Settles exactly the draft submitted, leaving any later edits open over this save's revision. */
export function useDraftField<T>({
  field,
  part,
  project,
  readers,
  rebase,
}: {
  readonly field: DraftField;
  readonly part: PartV1["part"];
  readonly project: string;
  readonly readers: Readers;
  readonly rebase?: (current: T, submitted: T, written: PromptWritten, change: PromptChange) => T;
}) {
  const [draft, setDraft, updateDraft] = useDraft<T>(part.id, field);
  const editor = useField({
    onSaved: (written, change) => {
      updateDraft((current) => {
        if (current === draft) {
          return null;
        }
        return current !== null && draft !== null && rebase !== undefined
          ? rebase(current, draft, written, change)
          : current;
      });
    },
    part,
    project,
    readers,
  });
  return { draft, editor, setDraft };
}
