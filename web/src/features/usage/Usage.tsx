import type { UsageStatus } from "@overlord/api/client/types.gen";
import {
  accountIds,
  accountRows,
  arrangedRows,
  dropIndex,
  type MimicAccountRow,
  type MimicAccounts,
  movedTo,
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
import { type KeyboardEvent, type PointerEvent, useLayoutEffect, useRef, useState } from "react";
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
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@/components/ui/popover";
import { Switch } from "@/components/ui/switch";
import { openLoginTab } from "@/lib/loginTab";
import { UsageForecast } from "./UsageForecast";
import { gaugeTone, UsageLine } from "./UsageLine";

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
      aria-label={`Name of ${row.label}`}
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
      aria-label={`Rename ${row.label}`}
      className={cn(
        "min-w-0 flex-1 cursor-text truncate rounded-sm text-left font-medium underline-offset-4 hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
        tone,
      )}
      onClick={() => {
        ended.current = false;
        setEditing(true);
      }}
      title="Rename"
      type="button"
    >
      {row.label}
    </button>
  );
}

/** How a row is moved: dragged by its handle, or the handle focused and moved with the arrow keys. */
interface RowMove {
  readonly onPointerDown: (e: PointerEvent<HTMLButtonElement>) => void;
  readonly onPointerMove: (e: PointerEvent<HTMLButtonElement>) => void;
  readonly onPointerUp: () => void;
  readonly onPointerCancel: () => void;
  readonly onKeyDown: (e: KeyboardEvent<HTMLButtonElement>) => void;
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
            aria-label={`Move ${row.label}`}
            className="cursor-grab touch-none active:cursor-grabbing"
            data-move-handle={row.id ?? undefined}
            onKeyDown={move.onKeyDown}
            onPointerCancel={move.onPointerCancel}
            onPointerDown={move.onPointerDown}
            onPointerMove={move.onPointerMove}
            onPointerUp={move.onPointerUp}
            size="icon-xs"
            title="Drag to reorder, or use the arrow keys"
            variant="ghost"
          >
            <GripVerticalIcon aria-hidden="true" />
          </Button>
        )}
        <AccountName onRename={onRename} row={row} />
        {usage?.stale ? <span className="shrink-0 text-warn">stale</span> : null}
        {usage === null || usage.lastError === null ? null : (
          <span className="shrink-0 text-destructive">refresh failing</span>
        )}
        {row.id === null ? null : (
          <>
            <Switch
              aria-label={`Use ${row.label}`}
              checked={row.enabled}
              disabled={busy}
              onCheckedChange={onEnabled}
              size="sm"
            />
            <Button
              aria-label={`Remove ${row.label}`}
              disabled={busy}
              onClick={onRemove}
              size="icon-xs"
              title="Remove from Mimic"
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
        <span className="text-muted-foreground">Off: Mimic sends it no request.</span>
      )}
    </li>
  );
}

/**
 * The accounts in the order they show (`read`, Mimic's, arranged by the owner's order), and how a row moves: dragged by
 * its handle, or stepped with the arrow keys, its handle keeping the focus and the move said in `moved`.
 */
function useAccountMoves(read: readonly MimicAccountRow[], accounts: MimicAccounts) {
  // A row being dragged: the order it would drop into, over Mimic's, so a refresh meanwhile cannot snap it back.
  const [drag, setDrag] = useState<{
    readonly id: string;
    readonly order: readonly string[];
  } | null>(null);
  const rows = arrangedRows(read, drag?.order ?? accounts.order, accounts.labels);
  const ids = accountIds(rows);
  const list = useRef<HTMLUListElement>(null);
  // The handle a key moved: its row is moved in the page, which drops the focus; it gets it back once the row is drawn.
  const keyMoved = useRef<string | null>(null);
  const [moved, setMoved] = useState("");
  // Every draw: the one after a key's move (the move and its announcement are one update) finds the ref set.
  useLayoutEffect(() => {
    const id = keyMoved.current;
    if (id === null) {
      return;
    }
    keyMoved.current = null;
    const handle = [
      ...(list.current?.querySelectorAll<HTMLElement>("[data-move-handle]") ?? []),
    ].find((el) => el.dataset.moveHandle === id);
    if (handle !== undefined && handle !== document.activeElement) {
      handle.focus();
    }
  });
  const moveOf = (row: MimicAccountRow): RowMove | null => {
    const { id } = row;
    if (id === null || ids.length < 2) {
      return null;
    }
    return {
      onKeyDown: (e) => {
        const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
        if (step === undefined) {
          return;
        }
        e.preventDefault();
        const next = movedTo(ids, id, ids.indexOf(id) + step);
        if (next !== ids) {
          keyMoved.current = id;
          setMoved(`${row.label} moved to ${next.indexOf(id) + 1} of ${next.length}.`);
          accounts.reorder(next);
        }
      },
      onPointerCancel: () => setDrag(null),
      onPointerDown: (e) => {
        if (e.button !== 0) {
          return;
        }
        e.currentTarget.setPointerCapture(e.pointerId);
        setDrag({ id, order: ids });
      },
      onPointerMove: (e) => {
        if (drag?.id !== id) {
          return;
        }
        const others = [
          ...(list.current?.querySelectorAll<HTMLElement>("li[data-account-id]") ?? []),
        ]
          .filter((li) => li.dataset.accountId !== id)
          .map((li) => li.getBoundingClientRect());
        const next = movedTo(drag.order, id, dropIndex(e.clientY, others));
        if (next !== drag.order) {
          setDrag({ id, order: next });
        }
      },
      onPointerUp: () => {
        if (drag?.id !== id) {
          return;
        }
        setDrag(null);
        const before = accountIds(arrangedRows(read, accounts.order, accounts.labels));
        if (drag.order.join("\n") !== before.join("\n")) {
          accounts.reorder(drag.order);
        }
      },
    };
  };
  return { drag, ids, list, moved, moveOf, rows };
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
    <div className="flex flex-col gap-1 text-[0.8125rem] leading-6">
      <UsageLine now={now} status={answer.status} whole />
      {stale ? (
        <p className="flex items-center gap-1 text-xs text-warn">
          <CloudOffIcon aria-hidden="true" className="size-3.5" />
          Not updating: overlordd isn't answering, so these are the last figures read.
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
          Accounts
        </h3>
        {managed ? (
          <Button onClick={accounts.openSignIn} size="xs" variant="ghost">
            <PlusIcon aria-hidden="true" />
            Add account
          </Button>
        ) : null}
      </div>
      {accounts.failure === null ? null : (
        <p className="text-xs text-destructive" role="alert">
          {accounts.failure}
        </p>
      )}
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
      <PopoverTitle className="text-sm font-medium">Subscription usage</PopoverTitle>
      <StatusLine answer={answer} now={now} stale={stale} />
      <UsageForecast forecast={forecast} hot={rowHot} onHot={setChartHot} />
      <AccountsHeading accounts={accounts} managed={managed} />
      {rows.length === 0 ? (
        <p className="text-xs text-muted-foreground">No account reported yet.</p>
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
        Figures from Mimic, as its status line shows them, read every 15 s.
        {ids.length < 2 ? null : " Mimic's round-robin takes the accounts in this order."}
      </p>
    </>
  );
}

/**
 * Adding a Mimic account: the sign-in page opens in a new tab; it ends on a code, pasted here with an optional name, and
 * Mimic adds the account to its pool.
 */
function AddAccountDialog({ accounts }: { readonly accounts: MimicAccounts }) {
  const { signIn } = accounts;
  const [code, setCode] = useState("");
  const [label, setLabel] = useState("");
  return (
    <Dialog
      onOpenChange={(open) => {
        if (!open) {
          setCode("");
          setLabel("");
          accounts.closeSignIn();
        }
      }}
      open={signIn.step !== "closed"}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Add a Mimic account</DialogTitle>
          <DialogDescription>
            Sign in to the Anthropic account in a new tab. The page ends on a code: paste it here
            and Mimic adds the account to its pool.
          </DialogDescription>
        </DialogHeader>
        {signIn.step === "code" ? (
          <form
            className="flex flex-col gap-3"
            id="mimic-sign-in"
            onSubmit={(e) => {
              e.preventDefault();
              accounts.finishSignIn(code, label);
            }}
          >
            <p className="text-muted-foreground text-sm">
              The sign-in page opened in a new tab.{" "}
              <a
                className="text-primary underline-offset-4 hover:underline"
                href={signIn.url}
                rel="noopener noreferrer"
                target="_blank"
              >
                Open it again
              </a>
            </p>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="mimic-sign-in-code">Code</Label>
              <Input
                autoComplete="off"
                className="font-mono"
                id="mimic-sign-in-code"
                onChange={(e) => setCode(e.target.value)}
                spellCheck={false}
                value={code}
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="mimic-sign-in-label">Name</Label>
              <Input
                autoComplete="off"
                id="mimic-sign-in-label"
                maxLength={200}
                onChange={(e) => setLabel(e.target.value)}
                placeholder="Anthropic"
                value={label}
              />
              <span className="text-muted-foreground text-xs">
                How the account shows in this list. Optional.
              </span>
            </div>
          </form>
        ) : null}
        {accounts.signInFailure === null ? null : (
          <p className="text-destructive text-sm" role="alert">
            {accounts.signInFailure}
          </p>
        )}
        <DialogFooter>
          {/* Keyed apart: one element reused would become the submit button before the start click's default action. */}
          {signIn.step === "code" ? (
            <Button disabled={accounts.finishing} form="mimic-sign-in" key="finish" type="submit">
              {accounts.finishing ? "Adding…" : "Add account"}
            </Button>
          ) : (
            <Button disabled={accounts.starting} key="start" onClick={accounts.startSignIn}>
              {accounts.starting ? "Opening…" : "Open the sign-in page"}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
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
          <span className="sr-only">Subscription</span>{" "}
          <span className="shrink-0 font-medium text-foreground">Usage</span>{" "}
          <span className="min-w-0 flex-1 overflow-hidden">
            <UsageLine now={now} status={answer.status} />
          </span>
          {stale ? (
            <span className="flex shrink-0 items-center gap-1 text-warn">
              <CloudOffIcon aria-hidden="true" className="size-3.5" />
              Not updating
            </span>
          ) : null}
          <ChevronUpIcon aria-hidden="true" className="size-3.5 shrink-0" />
        </PopoverTrigger>
        {/* Inset from the window's edge: flush with it, the popup's collision padding flips it to the other side. No
            taller than the room above the cell: the account list gives way first, then the whole popup scrolls. */}
        <PopoverContent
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
            <AlertDialogTitle>Remove {removing?.label} from Mimic?</AlertDialogTitle>
            <AlertDialogDescription>
              Mimic deletes the account and its credential. Adding it back takes a new sign-in. To
              stop using it for a while, switch it off instead.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <Button
              onClick={() => {
                if (removing?.id) {
                  accounts.remove(removing.id);
                }
                setRemoving(null);
              }}
              variant="destructive"
            >
              Remove
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
