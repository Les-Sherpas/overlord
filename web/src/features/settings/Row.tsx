/**
 * One setting: its label with what sets it apart (changed, asks to confirm, applies on restart), its description, its
 * control, a reset, then a short confirmation once a write lands or the server's refusal, which can be dismissed. A
 * `direct` row (main-only, or the owner's keypress alone) asks in a dialog before any write, as the panel's page did;
 * every other row writes at once. A switch row with a `remove` (a listed scout) has a Remove, which always asks and
 * says when the thing is on and is turned off first. The row lays out on its own width: side by side when there is
 * room for both, the control under the text when there is not (a phone, or text enlarged), save a switch, which stays
 * on the label line. Keyboard focus stays on the control through a write, a reset and a dismissed error.
 */

import type { SettingRow } from "@overlord/api/client/types.gen";
import { useSettingsKeyState } from "@overlord/api/settings/query";
import { describedBy } from "@overlord/core/fieldIds";
import { type ControlProps, editable } from "@overlord/core/settings/control";
import { foldNote } from "@overlord/core/settings/prose";
import { keyTrouble, useSettingRow } from "@overlord/core/settings/row";
import {
  defaultLabel,
  description,
  envNote,
  history,
  isVocab,
  mask,
  needed,
  readers,
  WORKSPACE_NAME,
  warningIsCallout,
  warningText,
} from "@overlord/core/settings/rows";
import { isScoutSource } from "@overlord/core/settings/scoutSource";
import { cn } from "cn";
import { LockIcon, RefreshCwIcon, RotateCcw, Trash2 } from "lucide-react";
import { memo, useCallback, useEffect, useId, useRef } from "react";
import { Callout } from "@/components/panel/Callout";
import { TAP_BAND_MIN_W } from "@/components/tapTarget";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useIsMobile } from "@/components/ui/use-mobile";
import { AccessControl } from "./controls/AccessControl";
import { AllowlistControl } from "./controls/AllowlistControl";
import { ChoiceControl } from "./controls/ChoiceControl";
import { ModelControl } from "./controls/ModelControl";
import { PromptControl } from "./controls/PromptControl";
import { AddSecretControl, SecretControl } from "./controls/SecretControl";
import { SwitchControl } from "./controls/SwitchControl";
import { TextControl } from "./controls/TextControl";
import { VocabControl } from "./controls/VocabControl";
import { rowText } from "./Row.i18n";
import { SourceIconButton } from "./SourceIconButton";
import { Ticks } from "./Ticks";

/** The list every row sits in: one bordered card, the rows divided. */
export const ROW_LIST = "flex flex-col divide-y rounded-md border bg-card";

/** One item of a pane's own list in a `ROW_LIST` card (a marketplace, an MCP server, a node, a grant): one wrapping line. */
export const LIST_ITEM = "flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3.5 text-sm";

/** A titled part's small heading above its list. */
export const PART_HEADING =
  "px-1 font-semibold text-muted-foreground text-2xs uppercase tracking-[0.08em]";

/**
 * What a control's first focusable element matches inside its row's control box (`[data-control]`): where focus goes
 * back to, and where a revealed row puts it. The box, not the row: a row's label may hold a button of its own.
 */
export const FOCUSABLE =
  "input:not([disabled]), button:not([disabled]), [role=switch], [role=combobox]";

/** A row's fold (More, Details): a line of small text, its touch target 44 px tall around it. */
const SUMMARY = `relative w-fit cursor-pointer py-1 marker:text-subtle-foreground ${TAP_BAND_MIN_W}`;

/**
 * The row's state, with keyboard focus kept on its control through a write, a reset and a refused write: a control the
 * request disabled or removed while the row (`item`) held focus gets it back, found in the control box (`box`).
 * `refocusAfterWrite` marks a write started from outside the row (its confirm dialog) as one that gives focus back.
 */
function useFocusKeptRow(project: string, row: SettingRow) {
  const item = useRef<HTMLLIElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const hadFocus = useRef(false);
  const focusControl = useCallback(
    () => box.current?.querySelector<HTMLElement>(FOCUSABLE)?.focus(),
    [],
  );
  const state = useSettingRow({
    beforeRequest: () => {
      hadFocus.current = item.current?.contains(document.activeElement) ?? false;
    },
    // A reset button that held focus is gone once the row is back at its default: focus goes to the control.
    onRefreshed: () =>
      requestAnimationFrame(() => {
        const at = document.activeElement;
        if (hadFocus.current && (at === null || at === document.body)) {
          focusControl();
        }
      }),
    project,
    row,
  });
  // A write the daemon refused leaves its control enabled again but with no focus (it was disabled while writing).
  const failed = state.error !== null;
  useEffect(() => {
    if (failed && hadFocus.current) {
      hadFocus.current = false;
      const at = document.activeElement;
      if (at === null || at === document.body) {
        focusControl();
      }
    }
  }, [failed, focusControl]);
  const refocusAfterWrite = () => {
    hadFocus.current = true;
  };
  return { box, focusControl, item, refocusAfterWrite, state };
}

/**
 * `label`, when given, is what the row shows inside a group that already names the rest (`Merge method` under its
 * repo); the row's own label stays its controls' accessible name. `quietAsk`: the section already says every change
 * asks to be confirmed, so the row does not.
 */
export const Row = memo(function Row({
  row,
  project,
  label,
  quietAsk = false,
}: {
  readonly row: SettingRow;
  readonly project: string;
  readonly label?: string;
  readonly quietAsk?: boolean;
}) {
  const id = useId();
  const { box, focusControl, item, refocusAfterWrite, state } = useFocusKeptRow(project, row);
  const phone = useIsMobile();
  const text = description(row);
  // On a phone a long note shows its first sentence; the rest is one tap away.
  const { head, rest } = phone ? foldNote(text) : { head: text, rest: "" };
  const warning = warningText(row);
  const ids = {
    desc: text === "" ? "" : rest === "" ? `${id}-desc` : `${id}-desc ${id}-rest`,
    error: state.error === null ? "" : `${id}-error`,
    warn: warning === "" ? "" : `${id}-warn`,
  };
  const props: ControlProps = {
    ...state.control,
    describedBy: describedBy(ids.desc, ids.warn, ids.error),
  };
  const inline = row.control.k === "switch";
  const trouble = keyTrouble(row);
  const detail = envNote(row);
  const asks = row.direct === true && editable(row) && !quietAsk;
  const restarts = row.applies === "restart";
  const descId = `${id}-desc`;
  const restId = `${id}-rest`;
  return (
    <li className="@container flex flex-col gap-1.5 px-4 py-3.5" data-setting={row.id} ref={item}>
      {/* Wide enough, a grid: the text in the flexible column, every row's control in one fixed column beside it. */}
      <div
        className={cn(
          "flex gap-x-4 gap-y-2 @2xl:grid @2xl:grid-cols-[minmax(0,1fr)_20rem] @2xl:items-start @2xl:gap-x-6",
          inline ? "items-start justify-between" : "flex-col",
        )}
      >
        <div className="flex min-w-0 flex-1 items-start gap-3">
          {isScoutSource(row.channel) ? (
            <SourceIconButton
              channel={row.channel}
              onError={state.setIconError}
              project={project}
            />
          ) : null}
          <div className="flex min-w-0 flex-1 flex-col gap-0.5">
            <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
              {row.changed ? (
                <span aria-hidden="true" className="size-1.5 shrink-0 rounded-[1px] bg-primary" />
              ) : null}
              <span className="font-semibold [overflow-wrap:break-word]">
                <Ticks text={label ?? row.label} />
              </span>
              {trouble === undefined ? null : <Badge variant="secondary">{trouble}</Badge>}
            </div>
            {row.changed || asks || restarts ? (
              <div className="flex flex-wrap items-center gap-x-3 text-2xs text-muted-foreground">
                {row.changed ? (
                  <span className="font-medium text-primary">{rowText("changed")}</span>
                ) : null}
                {asks ? (
                  <span className="inline-flex items-center gap-1">
                    <LockIcon aria-hidden="true" className="size-3" />
                    {rowText("asksToConfirm")}
                  </span>
                ) : null}
                {restarts ? (
                  <span className="inline-flex items-center gap-1">
                    <RefreshCwIcon aria-hidden="true" className="size-3" />
                    {rowText("onRestart")}
                  </span>
                ) : null}
              </div>
            ) : null}
            {text === "" ? null : (
              <p
                className="max-w-[40rem] font-sans text-pretty text-(length:--text-sm) text-muted-foreground leading-snug [overflow-wrap:break-word]"
                id={descId}
              >
                <Ticks text={head} />
              </p>
            )}
            {rest === "" ? null : (
              <details className="group/details text-muted-foreground text-xs">
                <summary className={SUMMARY}>{rowText("more")}</summary>
                <p
                  className="max-w-[40rem] pb-1 font-sans text-pretty text-(length:--text-sm) leading-snug [overflow-wrap:break-word]"
                  id={restId}
                >
                  <Ticks text={rest} />
                </p>
              </details>
            )}
            {row.key ? (
              <code className="break-all text-subtle-foreground text-2xs before:text-primary before:content-['$_'_/_'']">
                {row.key.path}
              </code>
            ) : null}
            {warning === "" || warningIsCallout(row) ? null : (
              <p
                className="max-w-[32rem] text-pretty text-(length:--text-sm) text-muted-foreground leading-snug [overflow-wrap:break-word]"
                id={ids.warn}
              >
                <Ticks text={warning} />
              </p>
            )}
            {row.sealed ? <Sealed project={project} sealed={row.sealed} /> : null}
            {detail === "" ? null : (
              <details className="group/details text-muted-foreground text-xs">
                <summary className={SUMMARY}>{rowText("details")}</summary>
                <p className="pb-1">{detail}</p>
              </details>
            )}
          </div>
        </div>
        {/*
         * The control fills the column and the reset (or remove) slot is always held beside it: every input, select
         * and combobox is one width with the same edges, reset button or none. A switch keeps its own size, at the
         * column's start.
         */}
        <div
          className={cn(
            "flex min-w-0 items-start gap-1",
            inline ? "shrink-0 @2xl:w-full pointer-coarse:gap-2" : "w-full",
          )}
          data-control={true}
          ref={box}
        >
          <div className="min-w-0 flex-1">
            <Control project={project} props={props} />
          </div>
          <div className="flex min-w-8 shrink-0 justify-end">
            {state.resettable ? (
              <Button
                aria-label={rowText("reset", { name: row.label })}
                disabled={state.writing}
                onClick={state.requestReset}
                size="icon"
                title={rowText("resetTo", { value: defaultLabel(row) })}
                variant="ghost"
              >
                <RotateCcw />
              </Button>
            ) : null}
            {state.removable ? (
              <Button
                aria-label={rowText("removeName", { name: row.label })}
                disabled={state.writing || state.removePending}
                onClick={() => state.setRemoving(true)}
                size="icon"
                title={rowText("removeFromList")}
                variant="ghost"
              >
                <Trash2 />
              </Button>
            ) : null}
          </div>
        </div>
      </div>
      {warning !== "" && warningIsCallout(row) ? (
        <Callout id={ids.warn} title={rowText("important")} tone="note">
          <Ticks text={warning} />
        </Callout>
      ) : null}
      {state.saved ? (
        <p className="text-muted-foreground text-sm">
          {rowText("saved", { restart: state.restart })}
        </p>
      ) : null}
      {state.error === null ? null : (
        <Callout
          id={ids.error}
          onDismiss={{
            dismiss: () => {
              state.dismissError();
              focusControl();
            },
            label: rowText("dismissError"),
          }}
          title={rowText("notSaved")}
          tone="fault"
        >
          {state.error}
        </Callout>
      )}
      {state.removable ? (
        <RemoveDialog
          onOpenChange={state.setRemoving}
          onRemove={state.startRemove}
          open={state.removing}
          row={row}
        />
      ) : null}
      <ConfirmDialog
        asking={state.asking}
        finalFocus={() => box.current?.querySelector<HTMLElement>(FOCUSABLE) ?? true}
        onCancel={state.cancelAsking}
        onConfirm={() => {
          // The control is disabled while the write runs: focus goes back to it once the re-read is in.
          refocusAfterWrite();
          state.confirmAsking();
        }}
        row={row}
        warning={warning}
      />
    </li>
  );
});

/** The confirmation a row's write asks for first: the setting, the question, what it changes, and the verb that writes. */
function ConfirmDialog({
  asking,
  finalFocus,
  onCancel,
  onConfirm,
  row,
  warning,
}: {
  readonly asking: { readonly question: string; readonly verb: string } | null;
  readonly finalFocus: () => HTMLElement | true;
  readonly onCancel: () => void;
  readonly onConfirm: () => void;
  readonly row: SettingRow;
  readonly warning: string;
}) {
  const tone = warning === "" ? "default" : "destructive";
  return (
    <AlertDialog onOpenChange={(open) => (open ? null : onCancel())} open={asking !== null}>
      {/* Back on the row's control once answered: a choice asked from its list has no opener left to go back to. */}
      <AlertDialogContent finalFocus={finalFocus}>
        <AlertDialogHeader>
          <AlertDialogTitle>
            <Ticks text={row.label} />
          </AlertDialogTitle>
          <AlertDialogDescription>{asking?.question ?? ""}</AlertDialogDescription>
          {/* A switch's note says what each side does: the consequence the owner confirms. */}
          {row.control.k === "switch" && row.note !== "" ? (
            <p className="text-muted-foreground text-sm">
              <Ticks text={row.note} />
            </p>
          ) : null}
          {warning === "" ? null : (
            <p className="text-foreground text-sm">
              <Ticks text={warning} />
            </p>
          )}
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{rowText("cancel")}</AlertDialogCancel>
          <Button onClick={onConfirm} variant={tone}>
            {asking?.verb ?? ""}
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

/** The confirmation before a listed scout comes off the list: what Remove does to it, and the button that does it. */
function RemoveDialog({
  row,
  open,
  onOpenChange,
  onRemove,
}: {
  readonly row: SettingRow;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly onRemove: () => void;
}) {
  const running = row.toggle?.enabled === true;
  const tone = running ? "destructive" : "default";
  return (
    <AlertDialog onOpenChange={onOpenChange} open={open}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{rowText("removeTitle", { name: row.label })}</AlertDialogTitle>
          <AlertDialogDescription>
            {rowText(running ? "removeRunning" : "removeComesOff")}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{rowText("cancel")}</AlertDialogCancel>
          <Button onClick={onRemove} variant={tone}>
            {rowText(running ? "turnOffAndRemove" : "remove")}
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

/** The control the row's `control` names. */
function Control({ props, project }: { readonly props: ControlProps; readonly project: string }) {
  const { row } = props;
  switch (row.control.k) {
    case "switch":
      return <SwitchControl {...props} />;
    case "enum":
    case "submenu":
      return <ChoiceControl {...props} />;
    case "model":
      return <ModelControl {...props} />;
    case "action":
      return <AddSecretControl project={project} row={row} />;
    case "secret":
      return <SecretControl project={project} row={row} />;
    case "allowlist":
      return <AllowlistControl {...props} source={row.control.source} />;
    case "access":
      return <AccessControl {...props} kind={row.control.kind} project={project} />;
    case "prompt":
      return <PromptControl {...props} />;
    default:
      return isVocab(row) && editable(row) ? (
        <VocabControl {...props} />
      ) : (
        <TextControl {...props} {...(row.id === WORKSPACE_NAME ? { unnamed: project } : {})} />
      );
  }
}

/**
 * A sealed secret's state, in neutral text: set (its mask) or not set, who reads it, and when it was set, rotated and
 * read. Not set says `needed` when a reader that runs now wants it; a stored value a running reader wants says it
 * can't be read while the key cannot open it. The Secrets pane's callout is where that trouble is loud.
 */
function Sealed({
  sealed,
  project,
}: {
  readonly sealed: NonNullable<SettingRow["sealed"]>;
  readonly project: string;
}) {
  const keyState = useSettingsKeyState(project);
  const keyOk = keyState === undefined || keyState === "ok";
  const who = readers(sealed);
  const when = history(sealed);
  const hasActiveReader = sealed.usedBy.some((u) => u.active);
  let state = <Badge variant="secondary">{rowText("notSet")}</Badge>;
  if (sealed.stored && !keyOk && hasActiveReader) {
    state = <Badge variant="secondary">{rowText("setUnreadable")}</Badge>;
  } else if (sealed.stored) {
    state = <Badge variant="secondary">{rowText("set", { mask: mask(sealed.hint) })}</Badge>;
  } else if (needed(sealed)) {
    state = <Badge variant="secondary">{rowText("notSetNeeded")}</Badge>;
  }
  return (
    <div className="flex flex-col items-start gap-0.5 text-sm">
      {state}
      {who === "" ? null : <span className="text-muted-foreground">{who}</span>}
      {when === "" ? null : <span className="text-muted-foreground">{when}</span>}
    </div>
  );
}
