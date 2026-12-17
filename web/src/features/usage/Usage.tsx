import type { UsageStatus } from "@overlord/api/client/types.gen";
import {
  accountRows,
  type MimicAccountRow,
  type MimicAccounts,
  useMimicAccounts,
} from "@overlord/core/usage/accounts";
import { forecastOfStatus } from "@overlord/core/usage/forecast";
import { useUsage, windowText } from "@overlord/core/usage/useUsage";
import { cn } from "cn";
import {
  ChevronUpIcon,
  CloudOffIcon,
  GaugeIcon,
  GripVerticalIcon,
  PlusIcon,
  Trash2Icon,
} from "lucide-react";
import { useRef, useState } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import { SHEET_ROW, STRIP_CELL } from "@/components/page/strip";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@/components/ui/popover";
import { Switch } from "@/components/ui/switch";
import { openLoginTab } from "@/lib/loginTab";
import { AddAccountDialog } from "./AddAccountDialog";
import { UsageForecast } from "./UsageForecast";
import { gaugeTone, UsageLine } from "./UsageLine";
import { usageText } from "./usage.i18n";
import { type RowMove, useAccountMoves } from "./useAccountMoves";

/**
 * An account's name, renamed in place: a click turns it into a field, Enter or leaving it saves, Escape puts the name
 * back. The field is the row's own state, so a refresh of the list leaves a name being typed alone.
 */
function AccountName({
  row,
  onRename,
}: {
  readonly row: MimicAccountRow;
  readonly onRename: ((label: string) => void) | null;
}) {
  const [editing, setEditing] = useState(false);
  // Enter, Escape and the blur that follows the field's removal end one edit once.
  const ended = useRef(false);
  const tone = !row.enabled && "text-muted-foreground";
  if (onRename === null) {
    return <span className={cn("min-w-0 flex-1 truncate font-medium", tone)}>{row.label}</span>;
  }
  const end = (save: boolean, value: string) => {
    if (ended.current) {
      return;
    }
    ended.current = true;
    setEditing(false);
    if (save) {
      onRename(value);
    }
  };
  return editing ? (
    <Input
      aria-label={usageText("nameOf", { label: row.label })}
      autoComplete="off"
      autoFocus
      className="h-6 flex-1 px-1.5 text-xs"
      defaultValue={row.label}
      maxLength={200}
      onBlur={(e) => end(true, e.currentTarget.value)}
      onFocus={(e) => e.currentTarget.select()}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          end(true, e.currentTarget.value);
        } else if (e.key === "Escape") {
          // The popover around the list closes on Escape too: this one only ends the edit.
          e.stopPropagation();
          end(false, "");
        }
      }}
      spellCheck={false}
    />
  ) : (
    <button
      aria-label={usageText("renameLabel", { label: row.label })}
      className={cn(
        "min-w-0 flex-1 cursor-text truncate rounded-sm text-left font-medium underline-offset-4 hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
        tone,
      )}
      onClick={() => {
        ended.current = false;
        setEditing(true);
      }}
      title={usageText("rename")}
      type="button"
    >
      {row.label}
    </button>
  );
}

/**
 * One account on two lines at every width, so rows stay aligned: its handle, its name with what is wrong with it
 * (stale, failing to refresh) and its controls on the right, then what each window has left and its reset, the 7-day
 * one in its gauge tone (red when little is left). An account that is off says so instead. Controls only for an account
 * Mimic names; a handle only while there are two to order.
 */
function AccountRow({
  row,
  now,
  hot,
  onHot,
  busy,
  dragging,
  move,
  onRename,
  onEnabled,
  onRemove,
}: {
  readonly row: MimicAccountRow;
  readonly now: number;
  readonly hot: boolean;
  readonly onHot: (on: boolean) => void;
  readonly busy: boolean;
  readonly dragging: boolean;
  readonly move: RowMove | null;
  readonly onRename: ((label: string) => void) | null;
  readonly onEnabled: (enabled: boolean) => void;
  readonly onRemove: () => void;
}) {
  const { usage } = row;
  const five = usage === null ? null : windowText("5h", usage.fiveHour, now);
  const seven = usage === null ? null : windowText("7d", usage.sevenDay, now);
  return (
    <li
      className={cn(
        "flex flex-col gap-0.5 rounded-sm px-1.5 py-1.5",
        (hot || dragging) && "bg-accent",
      )}
      data-account-id={row.id ?? undefined}
      data-dragging={dragging ? "true" : undefined}
      data-hot={hot ? "true" : undefined}
      onPointerEnter={() => onHot(true)}
      onPointerLeave={() => onHot(false)}
    >
      <span className="flex items-center gap-2">
        {move === null ? null : (
          <Button
            aria-label={usageText("move", { label: row.label })}
            className="cursor-grab touch-none active:cursor-grabbing"
            data-move-handle={row.id ?? undefined}
            onKeyDown={move.onKeyDown}
            onPointerCancel={move.onPointerCancel}
            onPointerDown={move.onPointerDown}
            onPointerMove={move.onPointerMove}
            onPointerUp={move.onPointerUp}
            size="icon-xs"
            title={usageText("dragToReorder")}
            variant="ghost"
          >
            <GripVerticalIcon aria-hidden="true" />
          </Button>
        )}
        <AccountName onRename={onRename} row={row} />
        {usage?.stale ? <span className="shrink-0 text-warn">{usageText("stale")}</span> : null}
        {usage === null || usage.lastError === null ? null : (
          <span className="shrink-0 text-destructive">{usageText("refreshFailing")}</span>
        )}
        {row.id === null ? null : (
          <>
            <Switch
              aria-label={usageText("use", { label: row.label })}
              checked={row.enabled}
              disabled={busy}
              onCheckedChange={onEnabled}
              size="sm"
            />
            <Button
              aria-label={usageText("removeLabel", { label: row.label })}
              disabled={busy}
              onClick={onRemove}
              size="icon-xs"
              title={usageText("removeFromMimic")}
              variant="ghost"
            >
              <Trash2Icon aria-hidden="true" />
            </Button>
          </>
        )}
      </span>
      {row.enabled ? (
        <span className="flex flex-wrap gap-x-3 tabular-nums">
          {five === null ? null : <span className="text-muted-foreground">{five}</span>}
          {seven === null ? null : (
            <span style={gaugeTone(usage?.sevenDay?.usedPct ?? 0)}>{seven}</span>
          )}
        </span>
      ) : (
        <span className="text-muted-foreground">{usageText("off")}</span>
      )}
    </li>
  );
}

/** The whole status line (the cell cuts it to one line, a phone to its key parts), and whether it is stale. */
function StatusLine({
  answer,
  now,
  stale,
}: {
  readonly answer: UsageStatus;
  readonly now: number;
  readonly stale: boolean;
}) {
  return (
    <div className="flex flex-col gap-1 text-(length:--text-sm) leading-6">
      <UsageLine now={now} status={answer.status} whole />
      {stale ? (
        <p className="flex items-center gap-1 text-xs text-warn">
          <CloudOffIcon aria-hidden="true" className="size-3.5" />
          {usageText("notUpdatingWhy")}
        </p>
      ) : null}
    </div>
  );
}

/** The Accounts heading, with Add account where Mimic names its accounts, and the last control's failure. */
function AccountsHeading({
  accounts,
  managed,
}: {
  readonly accounts: MimicAccounts;
  readonly managed: boolean;
}) {
  return (
    <>
      <div className="flex items-center justify-between gap-2 border-t pt-2">
        <h3 className="text-xs font-medium text-muted-foreground" id="usage-accounts">
          {usageText("accounts")}
        </h3>
        {managed ? (
          <Button onClick={accounts.openSignIn} size="xs" variant="ghost">
            <PlusIcon aria-hidden="true" />
            {usageText("addAccount")}
          </Button>
        ) : null}
      </div>
      {accounts.failure === null ? null : <ErrorLine size="xs">{accounts.failure}</ErrorLine>}
    </>
  );
}

/**
 * What the cell opens: the whole status line, the week's forecast, each account with its windows and controls (the
 * list scrolls past a few rows; the rest stays put), and where the figures come from.
 */
function Details({
  answer,
  now,
  stale,
  accounts,
  onRemove,
}: {
  readonly answer: UsageStatus;
  readonly now: number;
  readonly stale: boolean;
  readonly accounts: MimicAccounts;
  readonly onRemove: (row: MimicAccountRow) => void;
}) {
  const { drag, ids, list, moved, moveOf, rows } = useAccountMoves(
    accountRows(answer.status),
    accounts,
  );
  const forecast = forecastOfStatus(answer.status, now);
  // The account the list hovers lights its refills in the chart; the refills under the chart's cursor light theirs here.
  const [rowHot, setRowHot] = useState<number | null>(null);
  const [chartHot, setChartHot] = useState<readonly number[]>([]);
  // Accounts Mimic names can be added to; a Mimic that names none offers no controls.
  const managed = answer.status?.accounts !== undefined;
  return (
    <>
      <PopoverTitle className="text-sm font-medium">{usageText("subscriptionUsage")}</PopoverTitle>
      <StatusLine answer={answer} now={now} stale={stale} />
      <UsageForecast forecast={forecast} hot={rowHot} onHot={setChartHot} />
      <AccountsHeading accounts={accounts} managed={managed} />
      {rows.length === 0 ? (
        <p className="text-xs text-muted-foreground">{usageText("noAccount")}</p>
      ) : (
        // Scrolls past a few rows; its controls are tab stops, so focusing one brings its row into view.
        <ul
          aria-labelledby="usage-accounts"
          className="-mx-1.5 max-h-56 min-h-16 shrink divide-y overflow-y-auto overscroll-contain text-xs"
          data-testid="usage-accounts"
          ref={list}
        >
          {rows.map((row) => (
            <AccountRow
              busy={accounts.busy}
              dragging={drag !== null && drag.id === row.id}
              hot={
                row.usageIndex !== null &&
                (rowHot === row.usageIndex || chartHot.includes(row.usageIndex))
              }
              key={row.key}
              move={moveOf(row)}
              now={now}
              onEnabled={(enabled) => row.id !== null && accounts.setEnabled(row.id, enabled)}
              onHot={(on) => setRowHot(on ? row.usageIndex : null)}
              onRemove={() => onRemove(row)}
              onRename={
                row.id === null
                  ? null
                  : (label) => row.id !== null && accounts.rename(row.id, row.label, label)
              }
              row={row}
            />
          ))}
        </ul>
      )}
      <span aria-live="polite" className="sr-only">
        {moved}
      </span>
      <p className="text-xs text-muted-foreground">
        {usageText("figuresFrom")}
        {ids.length < 2 ? null : usageText("roundRobin")}
      </p>
    </>
  );
}

/**
 * The subscription usage: Mimic's status line, from Mimic itself, and nothing when Mimic does not answer (no step in
 * the app fixes that). A click opens the per-account details, and while overlordd is silent the last answer stays,
 * marked as not updating. A cell of the footer strip (`strip`), or a row at the foot of a phone's rail sheet (`sheet`).
 */
export function Usage({
  project,
  variant = "strip",
}: {
  readonly project: string;
  readonly variant?: "strip" | "sheet";
}) {
  const { answer, now, stale } = useUsage(project);
  const accounts = useMimicAccounts(project, openLoginTab);
  const [open, setOpen] = useState(false);
  const [removing, setRemoving] = useState<MimicAccountRow | null>(null);
  if (answer === undefined) {
    return null;
  }
  // A dialog opened from the popover is pressed outside it: the popover stays open behind it, to show the change.
  const dialogOpen = accounts.signIn.step !== "closed" || removing !== null;
  return (
    <>
      <Popover onOpenChange={(next) => (next || !dialogOpen) && setOpen(next)} open={open}>
        <PopoverTrigger
          className={cn(
            variant === "strip" ? STRIP_CELL : SHEET_ROW,
            variant === "strip" && "data-popup-open:bg-accent",
            stale && "grayscale",
          )}
        >
          {variant === "sheet" ? <GaugeIcon aria-hidden="true" /> : null}
          {/* Named by what it shows, after a main session a screen reader hears: speech input can say what it sees. The
              spaces between the spans make the name read as words; flex lays out none of them. */}
          <span className="sr-only">{usageText("subscription")}</span>{" "}
          <span className="shrink-0 font-medium text-foreground">{usageText("usage")}</span>{" "}
          <span className="min-w-0 flex-1 overflow-hidden">
            <UsageLine now={now} status={answer.status} />
          </span>
          {stale ? (
            <span className="flex shrink-0 items-center gap-1 text-warn">
              <CloudOffIcon aria-hidden="true" className="size-3.5" />
              {usageText("notUpdating")}
            </span>
          ) : null}
          <ChevronUpIcon aria-hidden="true" className="size-3.5 shrink-0" />
        </PopoverTrigger>
        {/* Inset from the window's edge: flush with it, the popup's collision padding flips it to the other side. No
            taller than the room above the cell: the account list gives way first, then the whole popup scrolls. */}
        <PopoverContent
          // i18n-ignore: an alignment token
          align={variant === "strip" ? "end" : "start"}
          alignOffset={12}
          className="max-h-(--available-height) w-[min(40rem,calc(100vw-1.5rem))] overflow-y-auto"
          side="top"
        >
          <Details
            accounts={accounts}
            answer={answer}
            now={now}
            onRemove={setRemoving}
            stale={stale}
          />
        </PopoverContent>
      </Popover>
      <AddAccountDialog accounts={accounts} />
      <AlertDialog onOpenChange={(next) => !next && setRemoving(null)} open={removing !== null}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {usageText("removeQuestion", { label: removing?.label ?? "" })}
            </AlertDialogTitle>
            <AlertDialogDescription>{usageText("removeWhat")}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{usageText("cancel")}</AlertDialogCancel>
            <Button
              onClick={() => {
                if (removing?.id) {
                  accounts.remove(removing.id);
                }
                setRemoving(null);
              }}
              variant="destructive"
            >
              {usageText("remove")}
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
