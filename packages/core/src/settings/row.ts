import type { SettingRow } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  type SettingChange,
  useRemoveSetting,
  useWriteSetting,
} from "@overlord/api/settings/writes";
import { useContext, useEffect, useState } from "react";
import { Announce } from "./announce";
import type { ControlProps } from "./control";
import { defaultLabel, worded } from "./rows";

/** How long the confirmation of a landed write stays under the row. */
const SAVED_MS = 4000;

/** The key row's state when it keeps secrets from being read. */
const KEY_TROUBLE: Readonly<Record<string, string>> = {
  mismatch: "wrong key",
  missing: "key missing",
};

/** What the key row says when the key cannot open secrets, in a word; undefined for any other row or a key in order. */
export function keyTrouble(row: SettingRow): string | undefined {
  return row.key ? KEY_TROUBLE[row.key.state] : undefined;
}

/** The question a `direct` row asks before `change` runs (its label is the dialog's title), and the button's verb. */
export function askOf(
  row: SettingRow,
  change: SettingChange,
): { readonly question: string; readonly verb: string } {
  if (change.unset) {
    return { question: `Reset it to its default (${defaultLabel(row)})?`, verb: "Reset" };
  }
  if (row.control.k === "switch") {
    const on = change.value === "on";
    return { question: `Turn this ${on ? "on" : "off"}?`, verb: on ? "Turn on" : "Turn off" };
  }
  return { question: `Set it to ${worded(row, change.value)}?`, verb: "Set" };
}

/** The confirmation of a landed write: shown at once, gone after {@link SAVED_MS}. */
function useSavedConfirmation() {
  const [saved, setSaved] = useState(false);
  useEffect(() => {
    if (!saved) {
      return;
    }
    const timer = setTimeout(() => setSaved(false), SAVED_MS);
    return () => clearTimeout(timer);
  }, [saved]);
  return [saved, setSaved] as const;
}

/**
 * A setting row's writes: a change goes out at once, or, for a `direct` row, waits for the owner's answer to
 * `asking`. A landed write counts in `landed`, says so (`saved`, the page's polite region) and reads the page again.
 * `beforeRequest` runs when a control asks for a write, `onRefreshed` once a write's re-read is in.
 */
export function useSettingWrite({
  row,
  project,
  beforeRequest,
  onRefreshed,
}: {
  readonly row: SettingRow;
  readonly project: string;
  readonly beforeRequest: () => void;
  readonly onRefreshed: () => void;
}) {
  const announce = useContext(Announce);
  const [asking, setAsking] = useState<SettingChange | null>(null);
  const [saved, setSaved] = useSavedConfirmation();
  // Counts landed writes: a control starts again from the stored value on each (a secret field empties), in place,
  // so keyboard focus stays where it was.
  const [landed, setLanded] = useState(0);
  const restart = row.applies === "restart" ? "applies at the next restart" : "applies now";
  const write = useWriteSetting(project, row.id, {
    onMutate: () => setSaved(false),
    onRefreshed,
    onWritten: () => {
      setLanded((n) => n + 1);
      setSaved(true);
      announce(`${row.label} saved, ${restart}.`);
    },
  });
  const request = (change: SettingChange) => {
    beforeRequest();
    if (row.direct) {
      setAsking(change);
    } else {
      write.mutate(change);
    }
  };
  return {
    asking: asking === null ? null : askOf(row, asking),
    cancelAsking: () => setAsking(null),
    confirmAsking: () => {
      if (asking !== null) {
        write.mutate(asking);
      }
      setAsking(null);
    },
    error: write.isError ? messageOf(write.error) : undefined,
    landed,
    request,
    reset: write.reset,
    restart,
    saved,
    writing: write.isPending,
  };
}

/**
 * One setting row: its writes (`useSettingWrite`), a listed scout's Remove with its confirmation, and why its icon
 * could not be changed. `control` is what the row hands its control, less the ids of its notes, which the view owns.
 */
export function useSettingRow(options: {
  readonly row: SettingRow;
  readonly project: string;
  readonly beforeRequest: () => void;
  readonly onRefreshed: () => void;
}) {
  const { row, project } = options;
  const announce = useContext(Announce);
  const write = useSettingWrite(options);
  const [removing, setRemoving] = useState(false);
  // Why the scout's icon could not be changed: the row says it with its other errors.
  const [iconError, setIconError] = useState<string | null>(null);
  const remove = useRemoveSetting(project, row.id, () => announce(`${row.label} removed.`));
  const removeError = remove.isError ? messageOf(remove.error) : null;
  const error = write.error ?? removeError ?? iconError;
  const control: Omit<ControlProps, "describedBy"> = {
    disabled: write.writing || remove.isPending,
    error: write.error,
    landed: write.landed,
    reset: row.default === undefined ? null : () => write.request({ unset: true }),
    row,
    write: (value, modelChoice) =>
      write.request(
        modelChoice === undefined ? { unset: false, value } : { unset: false, value, modelChoice },
      ),
  };
  return {
    asking: write.asking,
    cancelAsking: write.cancelAsking,
    confirmAsking: write.confirmAsking,
    control,
    dismissError: () => {
      write.reset();
      remove.reset();
      setIconError(null);
    },
    error,
    removable: row.remove !== undefined && row.control.k === "switch",
    removePending: remove.isPending,
    removing,
    requestReset: () => write.request({ unset: true }),
    resettable: row.changed && row.default !== undefined,
    restart: write.restart,
    saved: write.saved,
    setIconError,
    setRemoving,
    startRemove: () => {
      setRemoving(false);
      remove.mutate();
    },
    writing: write.writing,
  };
}
