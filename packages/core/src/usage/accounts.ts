import type { UsageStatus } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  useFinishMimicSignIn,
  useRemoveMimicAccount,
  useRenameMimicAccount,
  useReorderMimicAccounts,
  useSetMimicAccountEnabled,
  useStartMimicSignIn,
} from "@overlord/api/usage/accounts";
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { type LoginTarget, webPage } from "../settings/mcpServers";
import type { UsageAccount } from "./useUsage";

/**
 * One account of the Usage panel's list: Mimic's account (`id`, null when Mimic does not name its accounts, so no
 * control applies to it), whether it is on, and its usage with its place in `usage.accounts` (the forecast's
 * `accountIndex`), null while it is off (Mimic reads no usage of an account that is off).
 */
export interface MimicAccountRow {
  readonly key: string;
  readonly id: string | null;
  readonly label: string;
  readonly enabled: boolean;
  readonly usage: UsageAccount | null;
  readonly usageIndex: number | null;
}

const UNNAMED = "unnamed account";

/**
 * The list: Mimic's accounts in its order, off ones included, each with its usage (`usage.accounts[].key` is
 * `acct-<id>`), then any usage no account names. A Mimic that sends no account list gives its usage rows alone.
 */
export function accountRows(status: UsageStatus["status"]): readonly MimicAccountRow[] {
  const usage = status?.usage?.accounts ?? [];
  const usageRow = (u: UsageAccount, i: number): MimicAccountRow => ({
    enabled: true,
    id: null,
    key: `usage-${i}`,
    label: u.label ?? UNNAMED,
    usage: u,
    usageIndex: i,
  });
  const pool = status?.accounts;
  if (pool === undefined) {
    return usage.map(usageRow);
  }
  const named = new Set<number>();
  const rows = pool.map((account): MimicAccountRow => {
    const i = usage.findIndex((u) => u.key === `acct-${account.id}`);
    const found = i === -1 ? null : usage[i];
    if (found !== undefined && found !== null) {
      named.add(i);
    }
    return {
      enabled: account.enabled,
      id: account.id,
      key: `account-${account.id}`,
      label: found?.label ?? (account.label === "" ? UNNAMED : account.label),
      usage: found ?? null,
      usageIndex: found === null || found === undefined ? null : i,
    };
  });
  return [...rows, ...usage.flatMap((u, i) => (named.has(i) ? [] : [usageRow(u, i)]))];
}

/**
 * The rows as the panel shows them: a name being saved in place of Mimic's, and Mimic's accounts in `order` (every
 * account's id) while one is being dragged or saved. An account `order` lacks (added meanwhile) keeps its place after
 * the others, one that left is gone, and the usage rows no account names stay last.
 */
export function arrangedRows(
  rows: readonly MimicAccountRow[],
  order: readonly string[] | null,
  labels: ReadonlyMap<string, string>,
): readonly MimicAccountRow[] {
  const named = rows.flatMap((row) => {
    const label = row.id === null ? undefined : labels.get(row.id);
    return row.id === null ? [] : [label === undefined ? row : { ...row, label }];
  });
  const unnamed = rows.filter((row) => row.id === null);
  if (order !== null) {
    const rank = (row: MimicAccountRow) => {
      const at = order.indexOf(row.id ?? "");
      return at === -1 ? order.length : at;
    };
    named.sort((a, b) => rank(a) - rank(b));
  }
  return [...named, ...unnamed];
}

/** The ids of the accounts Mimic names, in the rows' order: the list a new order sends. */
export function accountIds(rows: readonly MimicAccountRow[]): readonly string[] {
  return rows.flatMap((row) => (row.id === null ? [] : [row.id]));
}

/** `ids` with `id` moved to `to` (clamped to the list); the same list when that is where it already is. */
export function movedTo(ids: readonly string[], id: string, to: number): readonly string[] {
  const from = ids.indexOf(id);
  const rest = ids.filter((other) => other !== id);
  const at = Math.max(0, Math.min(rest.length, to));
  return from === -1 || from === at ? ids : [...rest.slice(0, at), id, ...rest.slice(at)];
}

/**
 * Where a dragged row goes, the pointer at `y`, among the other rows as they now lie (`others`, top to bottom): after
 * each one whose middle the pointer passed. Measured against the others only, a row moved under the pointer does not
 * flip back on the next move.
 */
export function dropIndex(
  y: number,
  others: readonly { readonly top: number; readonly bottom: number }[],
): number {
  return others.filter((row) => (row.top + row.bottom) / 2 < y).length;
}

/** Where the add dialog stands: closed, ready to open the sign-in page, or waiting for the code that page shows. */
export type SignInStep =
  | { readonly step: "closed" }
  | { readonly step: "start" }
  | { readonly step: "code"; readonly url: string };

/** What the code field must hold: the page shows `<code>#<state>`, and Mimic needs both halves. */
export function signInCodeError(code: string): string | null {
  const trimmed = code.trim();
  if (trimmed === "") {
    return "Paste the code the sign-in page shows.";
  }
  const [head, state] = trimmed.split("#", 2);
  if (head === "" || state === undefined || state === "") {
    return "Paste the whole code, with the part after #.";
  }
  return null;
}

/**
 * Adding a Mimic account: the sign-in page opened in a tab prepared in the click, then the pasted code finishing it.
 * The Usage panel's add dialog and the "Connect your Claude account" card (a hub with no account) both drive it.
 */
export interface MimicSignInFlow {
  readonly signIn: SignInStep;
  /** Why the last step did not happen: a code that does not fit, or Mimic's refusal. */
  readonly signInFailure: string | null;
  readonly starting: boolean;
  readonly finishing: boolean;
  readonly openSignIn: () => void;
  readonly closeSignIn: () => void;
  /** Opens the sign-in page: call it in the click, which prepares the tab. */
  readonly startSignIn: () => void;
  readonly finishSignIn: (code: string, label: string) => void;
}

export function useMimicSignIn(project: string, openTarget: () => LoginTarget): MimicSignInFlow {
  const [signIn, setSignIn] = useState<SignInStep>({ step: "closed" });
  const [signInFailure, setSignInFailure] = useState<string | null>(null);
  const pending = useRef<{ readonly target: LoginTarget } | null>(null);
  const cancelPending = useCallback(() => {
    const current = pending.current;
    pending.current = null;
    current?.target.cancel();
  }, []);
  // Cancel as the page unmounts, before a late start can navigate a tab.
  useLayoutEffect(() => cancelPending, [cancelPending]);

  const start = useStartMimicSignIn<{ readonly target: LoginTarget }>({
    onFailed: (e, started) => {
      if (pending.current === started) {
        cancelPending();
        setSignInFailure(messageOf(e));
      }
    },
    onStarted: ({ url }, started) => {
      if (pending.current !== started) {
        return;
      }
      if (!webPage(url)) {
        cancelPending();
        setSignInFailure(`Mimic's sign-in page is no web address: ${url}`);
        return;
      }
      pending.current = null;
      started.target.show(url);
      setSignIn({ step: "code", url });
    },
  });
  const finish = useFinishMimicSignIn(project);
  return {
    closeSignIn: () => {
      cancelPending();
      // Detach local callbacks from both mutations. An accepted finish still updates the shared usage cache.
      start.reset();
      finish.reset();
      setSignIn({ step: "closed" });
      setSignInFailure(null);
    },
    finishing: finish.isPending,
    finishSignIn: (code: string, label: string) => {
      const refused = signInCodeError(code);
      if (refused !== null) {
        setSignInFailure(refused);
        return;
      }
      setSignInFailure(null);
      const name = label.trim();
      finish.mutate(name === "" ? { code: code.trim() } : { code: code.trim(), label: name }, {
        onError: (e) => setSignInFailure(messageOf(e)),
        onSuccess: () => setSignIn({ step: "closed" }),
      });
    },
    openSignIn: () => {
      setSignInFailure(null);
      setSignIn({ step: "start" });
    },
    signIn,
    signInFailure,
    startSignIn: () => {
      if (pending.current !== null) {
        return;
      }
      const starting = { target: openTarget() };
      pending.current = starting;
      setSignInFailure(null);
      start.mutate(starting);
    },
    starting: start.isPending,
  };
}

/**
 * The Usage panel's account controls: the add dialog's steps (`MimicSignInFlow`), switching an account on or off,
 * renaming one, reordering them, removing one, and the last failure of each. A name or an order being saved shows at
 * once (`labels`, `order`) and gives way to Mimic's answer, or to Mimic's unchanged list when it refuses.
 */
export interface MimicAccounts extends MimicSignInFlow {
  /** A switch or a removal is under way. */
  readonly busy: boolean;
  /** Why the last switch, rename, reorder or removal did not happen. */
  readonly failure: string | null;
  readonly setEnabled: (id: string, enabled: boolean) => void;
  readonly remove: (id: string) => void;
  /** Names being saved, by account id. */
  readonly labels: ReadonlyMap<string, string>;
  /** The order being saved, every account's id; null while none is. */
  readonly order: readonly string[] | null;
  /** Renames `id`, shown as `from`, to `to` trimmed; a blank or unchanged name changes nothing. */
  readonly rename: (id: string, from: string, to: string) => void;
  /** Saves `ids` as Mimic's order. One asked while another is saving is sent once Mimic answered it, the latest only. */
  readonly reorder: (ids: readonly string[]) => void;
}

function useAccountRenames(project: string, setFailure: (failure: string | null) => void) {
  interface Rename {
    readonly id: string;
    readonly label: string;
  }
  const renaming = useRenameMimicAccount(project);
  const [labels, setLabels] = useState<ReadonlyMap<string, string>>(new Map());
  const pending = useRef(new Map<string, Rename>());
  const settle = (edit: Rename) => {
    if (pending.current.get(edit.id) !== edit) {
      return false;
    }
    pending.current.delete(edit.id);
    setLabels((now) => {
      const left = new Map(now);
      left.delete(edit.id);
      return left;
    });
    return true;
  };
  return {
    labels,
    rename: (id: string, from: string, to: string) => {
      const label = to.trim();
      if (label === "" || label === from) {
        return;
      }
      const edit = { id, label };
      pending.current.set(id, edit);
      setFailure(null);
      setLabels((now) => new Map(now).set(id, label));
      renaming.mutateAsync(edit).then(
        () => settle(edit),
        (e: unknown) => {
          if (settle(edit)) {
            setFailure(messageOf(e));
          }
        },
      );
    },
  };
}

export function useMimicAccounts(project: string, openTarget: () => LoginTarget): MimicAccounts {
  const flow = useMimicSignIn(project, openTarget);
  const [failure, setFailure] = useState<string | null>(null);
  const enable = useSetMimicAccountEnabled(project);
  const remove = useRemoveMimicAccount(project);
  const renames = useAccountRenames(project, setFailure);
  const reordering = useReorderMimicAccounts(project);
  const [order, setOrder] = useState<readonly string[] | null>(null);
  // Coalesce moves while an order is saving: only the latest requested order waits here.
  const saving = useRef(false);
  const queued = useRef<readonly string[] | null>(null);
  const saveOrder = (ids: readonly string[]) => {
    saving.current = true;
    reordering.mutateAsync(ids).then(
      () => {
        const next = queued.current;
        queued.current = null;
        if (next !== null) {
          saveOrder(next);
          return;
        }
        saving.current = false;
        setOrder(null);
      },
      (e: unknown) => {
        queued.current = null;
        saving.current = false;
        setOrder(null);
        setFailure(messageOf(e));
      },
    );
  };
  return {
    ...flow,
    ...renames,
    busy: enable.isPending || remove.isPending,
    failure,
    order,
    remove: (id: string) => {
      setFailure(null);
      remove.mutate(id, { onError: (e) => setFailure(messageOf(e)) });
    },
    reorder: (ids: readonly string[]) => {
      setFailure(null);
      setOrder(ids);
      if (saving.current) {
        queued.current = ids;
        return;
      }
      saveOrder(ids);
    },
    setEnabled: (id: string, enabled: boolean) => {
      setFailure(null);
      enable.mutate({ enabled, id }, { onError: (e) => setFailure(messageOf(e)) });
    },
  };
}
