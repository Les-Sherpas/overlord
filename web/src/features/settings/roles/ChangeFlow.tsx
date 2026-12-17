import type { Profile } from "@overlord/api/client/types.gen";
import type { PromptChange, PromptWritten } from "@overlord/api/prompts/roles";
import { type Pending, usePromptSave } from "@overlord/core/prompts/promptSave";
import { type ConfirmWords, problemText } from "@overlord/core/prompts/roles";
import { useState } from "react";
import { Callout } from "@/components/panel/Callout";
import { ConfirmChange } from "./ConfirmChange";
import { confirmChangeText } from "./ConfirmChange.i18n";

/** Starts a change under the words its confirm asks with, said from its preview (who it reaches). */
export type StartChange = (change: PromptChange, asked: (pending: Pending) => ConfirmWords) => void;

/**
 * A change of the stacks' shape (a fork, a role reading a part or no longer, a promotion, a deletion): always
 * previewed, then confirmed in the dialog that names who it reaches, under the words `start` gave it. `problem` says a
 * refusal where the change was asked; `dialog` is the confirm.
 */
export function useChangeFlow({
  project,
  titles,
  onSaved,
}: {
  readonly project: string;
  readonly titles: Readonly<Partial<Record<Profile, string>>>;
  readonly onSaved?: (written: PromptWritten) => void;
}) {
  const [words, setWords] = useState<{ readonly of: (pending: Pending) => ConfirmWords }>({
    of: () => ({ button: "", title: "" }),
  });
  const flow = usePromptSave({ confirmed: true, onSaved: onSaved ?? (() => undefined), project });
  const said = [
    ...flow.refused.map((p) => problemText(p, titles)),
    ...(flow.error === null ? [] : [flow.error]),
  ];
  const problem =
    said.length === 0 ? null : (
      <Callout className="max-w-none" title={confirmChangeText("notChanged")} tone="fault">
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
      onConfirm={(note) => void flow.confirm(note)}
      pending={flow.pending}
      titles={titles}
      words={words.of}
    />
  );
  const start: StartChange = (change, asked) => {
    setWords({ of: asked });
    void flow.save(change);
  };
  return { busy: flow.busy, dialog, pending: flow.pending, problem, start };
}
