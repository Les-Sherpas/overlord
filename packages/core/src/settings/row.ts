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
import { settingsFieldsText } from "./settingsRows.i18n";

/** How long the confirmation of a landed write stays under the row. */
const SAVED_MS = 4000;

/** What the key row says when the key cannot open secrets, in a word; undefined for any other row or a key in order. */
export function keyTrouble(row: SettingRow): string | undefined {
  switch (row.key?.state) {
    case "mismatch":
      return settingsFieldsText("keyMismatch");
    case "missing":
      return settingsFieldsText("keyMissing");
    default:
      return undefined;
  }
}

/** The question a `direct` row asks before `change` runs (its label is the dialog's title), and the button's verb. */
export function askOf(
  row: SettingRow,
  change: SettingChange,
): { readonly question: string; readonly verb: string } {
  if (change.unset) {
    return {
      question: settingsFieldsText("askReset", { label: defaultLabel(row) }),
      verb: settingsFieldsText("verbReset"),
    };
  }
  if (row.control.k === "switch") {
    const on = change.value === "on";
    return {
      question: settingsFieldsText(on ? "askTurnOn" : "askTurnOff"),
      verb: settingsFieldsText(on ? "turnOn" : "turnOff"),
    };
  }
  return {
    question: settingsFieldsText("askSet", { value: worded(row, change.value) }),
    verb: settingsFieldsText("verbSet"),
  };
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
  const restart = settingsFieldsText(row.applies === "restart" ? "appliesRestart" : "appliesNow");
  const write = useWriteSetting(project, row.id, {
    onMutate: () => setSaved(false),
    onRefreshed,
    onWritten: () => {
      setLanded((n) => n + 1);
      setSaved(true);
      announce(settingsFieldsText("savedNote", { label: row.label, when: restart }));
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
  const remove = useRemoveSetting(project, row.id, () =>
    announce(settingsFieldsText("removedNote", { label: row.label })),
  );
  const removeError = remove.isError ? messageOf(remove.error) : null;
  const error = write.error ?? removeError ?? iconError;
  const control: Omit<ControlProps, "describedBy"> = {
    disabled: write.writing || remove.isPending,
    error: write.error,
    landed: write.landed,
    reset: row.default === undefined ? null : () => write.request({ unset: true }),
    row,
    write: (value) => write.request({ unset: false, value }),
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
