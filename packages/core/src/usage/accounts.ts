import type { UsageStatus } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  useFinishMimicSignIn,
  useRemoveMimicAccount,
  useSetMimicAccountEnabled,
  useStartMimicSignIn,
} from "@overlord/api/usage/accounts";
import { useState } from "react";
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
 * The Usage panel's account controls: the add dialog's steps (the sign-in page opened in a tab prepared in the click,
 * then the pasted code finishing it), switching an account on or off, removing one, and the last failure of each.
 */
export interface MimicAccounts {
  readonly signIn: SignInStep;
  /** Why the dialog's last step did not happen: a code that does not fit, or Mimic's refusal. */
  readonly signInFailure: string | null;
  readonly starting: boolean;
  readonly finishing: boolean;
  readonly openSignIn: () => void;
  readonly closeSignIn: () => void;
  /** Opens the sign-in page: call it in the click, which prepares the tab. */
  readonly startSignIn: () => void;
  readonly finishSignIn: (code: string, label: string) => void;
  /** A switch or a removal is under way. */
  readonly busy: boolean;
  /** Why the last switch or removal did not happen. */
  readonly failure: string | null;
  readonly setEnabled: (id: string, enabled: boolean) => void;
  readonly remove: (id: string) => void;
}

export function useMimicAccounts(project: string, openTarget: () => LoginTarget): MimicAccounts {
  const [signIn, setSignIn] = useState<SignInStep>({ step: "closed" });
  const [signInFailure, setSignInFailure] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const start = useStartMimicSignIn<LoginTarget>({
    onFailed: (e, target) => {
      target.cancel();
      setSignInFailure(messageOf(e));
    },
    onStarted: ({ url }, target) => {
      if (!webPage(url)) {
        target.cancel();
        setSignInFailure(`Mimic's sign-in page is no web address: ${url}`);
        return;
      }
      target.show(url);
      setSignIn({ step: "code", url });
    },
  });
  const finish = useFinishMimicSignIn(project);
  const enable = useSetMimicAccountEnabled(project);
  const remove = useRemoveMimicAccount(project);
  return {
    busy: enable.isPending || remove.isPending,
    closeSignIn: () => {
      setSignIn({ step: "closed" });
      setSignInFailure(null);
    },
    failure,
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
    finishing: finish.isPending,
    openSignIn: () => {
      setSignInFailure(null);
      setSignIn({ step: "start" });
    },
    remove: (id: string) => {
      setFailure(null);
      remove.mutate(id, { onError: (e) => setFailure(messageOf(e)) });
    },
    setEnabled: (id: string, enabled: boolean) => {
      setFailure(null);
      enable.mutate({ enabled, id }, { onError: (e) => setFailure(messageOf(e)) });
    },
    signIn,
    signInFailure,
    startSignIn: () => {
      setSignInFailure(null);
      start.mutate(openTarget());
    },
    starting: start.isPending,
  };
}
