import {
  writeChantierAdd,
  writeChantierDone,
  writeChantierUndone,
} from "@overlord/api/chantiers/query";
import type { ChantierStep } from "@overlord/api/client/types.gen";
import type { RowMotion } from "../inbox/leaving";
import { ROW_UNDO_MS } from "../inbox/marks";
import type { Act } from "../panel/actions";
import { tickStepText } from "./tickStep.i18n";

/** The key a step's row is animated under: its chantier and its line. */
export function stepKey(chantier: string, step: Pick<ChantierStep, "line">): string {
  return `${chantier}\n${step.line}`;
}

/**
 * A step's check: its line moves to the done file. The row fades out and the ones below close up; the toast offers Undo
 * for as long as a todo row's, which puts the line back where it was among the open steps. `refresh` reads the card
 * again once a write settled, ahead of the change stream's own topic.
 */
export function tickStep({
  chantier,
  motion,
  project,
  refresh,
  step,
}: {
  readonly chantier: string;
  readonly step: ChantierStep;
  readonly project: string;
  readonly motion: RowMotion | null;
  readonly refresh: () => Promise<unknown>;
}): Act {
  const key = stepKey(chantier, step);
  return {
    failed: tickStepText("tickFailed", { text: step.text }),
    label: tickStepText("done", { text: step.text }),
    pending: tickStepText("moving"),
    run: async () => {
      motion?.leave(key);
      try {
        await writeChantierDone(project, chantier, step);
      } catch (thrown) {
        motion?.settle(key);
        throw thrown;
      } finally {
        await refresh();
      }
    },
    undo: {
      failed: tickStepText("backFailed", { text: step.text }),
      label: tickStepText("back", { text: step.text }),
      pending: tickStepText("bringingBack"),
      run: async () => {
        motion?.restore(key);
        try {
          await writeChantierUndone(project, chantier, step);
        } finally {
          await refresh();
        }
      },
    },
    undoFor: ROW_UNDO_MS,
  };
}

/** A new step from the card's field: `- [ ] text` under `chantier`; the card reads the file again once it settled. */
export function addStep({
  chantier,
  project,
  refresh,
  text,
}: {
  readonly chantier: string;
  readonly project: string;
  readonly refresh: () => Promise<unknown>;
  readonly text: string;
}): Act {
  return {
    failed: tickStepText("addFailed", { text }),
    label: tickStepText("added", { chantier, text }),
    pending: tickStepText("adding"),
    run: async () => {
      try {
        await writeChantierAdd(project, chantier, text);
      } finally {
        await refresh();
      }
    },
  };
}
