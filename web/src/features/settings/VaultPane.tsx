/**
 * Settings → Vault: the grants open now on the nodes' password managers, each with its Revoke, then each node with the
 * vaults it can open, whether it is online, the release it runs and its move to the central's release. An agent asks
 * for a grant with `credential_grant`; the user approves it with Touch ID on the Mac node, which signs in and holds the
 * session. Nothing here takes a password.
 */

import { messageOf } from "@overlord/api/errors";
import {
  useRevokeVaultGrant,
  type VaultGrantView,
  type VaultNodeView,
  vaultCapabilities,
  vaultQuery,
} from "@overlord/api/vault";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { agoPast, clockTime, MINUTE_MS, msOf } from "@overlord/core/time";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { useState } from "react";
import { Callout } from "@/components/panel/Callout";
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
import { PART_HEADING, ROW_LIST } from "./Row";

/** Each password manager's name as its maker writes it; a capability this page does not know reads as sent. */
const PROVIDER_NAMES: Readonly<Record<string, string>> = {
  "1password": "1Password",
  bitwarden: "Bitwarden",
};

function providerName(provider: string): string {
  return PROVIDER_NAMES[provider] ?? provider;
}

const HOUR_MINUTES = 60;

/** What is left of a grant, in hours and minutes (`1h 5m left`); one past its deadline is closing on its node. */
export function timeLeft(untilMs: number, now: number): string {
  const minutes = Math.floor((untilMs - now) / MINUTE_MS);
  if (untilMs <= now) {
    return "Closing";
  }
  if (minutes < 1) {
    return "Under a minute left";
  }
  const hours = Math.floor(minutes / HOUR_MINUTES);
  const rest = minutes % HOUR_MINUTES;
  return hours === 0 ? `${rest}m left` : `${hours}h ${rest}m left`;
}

function GrantRow({
  grant,
  now,
  revoking,
  onRevoke,
}: {
  readonly grant: VaultGrantView;
  readonly now: number;
  readonly revoking: boolean;
  readonly onRevoke: () => void;
}) {
  const until = msOf(grant.until_ts);
  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3.5 text-sm">
      <div className="flex min-w-0 flex-[1_1_16rem] flex-col gap-0.5">
        <span className="flex flex-wrap items-baseline gap-x-2">
          <span className="font-medium">{providerName(grant.provider)}</span>
          <span className="text-muted-foreground text-xs">on {grant.node_name}</span>
        </span>
        {/* The agent's own words: they may hold a path or a URL with no break in it. */}
        <span className="max-w-[65ch] text-pretty wrap-anywhere">{grant.reason}</span>
        <span className="text-muted-foreground text-xs">
          Asked by <span className="font-mono">{grant.session}</span>
          {" · "}opened {agoPast(msOf(grant.opened_ts), now)}
        </span>
      </div>
      <div className="ms-auto flex items-center gap-3">
        <span className="flex flex-col items-end text-xs tabular-nums">
          <span className="font-medium">{timeLeft(until, now)}</span>
          <span className="text-muted-foreground">
            until <time dateTime={new Date(until).toISOString()}>{clockTime(until)}</time>
          </span>
        </span>
        <Button
          aria-label={`Revoke the ${providerName(grant.provider)} grant on ${grant.node_name}`}
          disabled={revoking}
          onClick={onRevoke}
          size="sm"
          variant="outline"
        >
          {revoking ? "Revoking…" : "Revoke"}
        </Button>
      </div>
    </li>
  );
}

/** Online or offline as a dot told apart by fill as well as colour, with the word beside it for every reader. */
function OnlineMark({ online }: { readonly online: boolean }) {
  return (
    <span className="inline-flex items-center gap-1.5 font-normal text-muted-foreground text-xs">
      <span
        aria-hidden="true"
        className={cn(
          "inline-flex size-2 shrink-0 rounded-full",
          online ? "bg-ok-core" : "border border-subtle-foreground",
        )}
      />
      {online ? "Online" : "Offline"}
    </span>
  );
}

/**
 * The release a node runs and its move to the central's: a node follows the central's release by itself, and takes
 * no session while it runs another.
 */
function ReleaseLine({ node }: { readonly node: VaultNodeView }) {
  const { upgrade, version } = node;
  if (version === null && upgrade === null) {
    return null;
  }
  const move =
    upgrade === null
      ? node.on_central_release
        ? null
        : "Moves to the central's release on its next connection"
      : upgrade.state === "installing"
        ? `Installing ${upgrade.version}…`
        : upgrade.state === "restarting"
          ? `Restarting into ${upgrade.version} once its sessions' turns end…`
          : null;
  return (
    <span className="flex basis-full flex-col gap-0.5 text-muted-foreground text-xs">
      <span>
        {version === null ? "Release unknown" : `Overlord ${version}`}
        {move === null ? null : ` · ${move}`}
      </span>
      {upgrade?.state === "failed" ? (
        // The node's own words: a URL or a path may have no break in it.
        <span className="max-w-[65ch] text-pretty text-warn wrap-anywhere">
          Could not move to {upgrade.version}: {upgrade.detail ?? "no detail"}. It takes no session
          and tries again on its next connection.
        </span>
      ) : null}
    </span>
  );
}

function NodeRow({ node }: { readonly node: VaultNodeView }) {
  const vaults = vaultCapabilities(node);
  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3.5 text-sm">
      <span className="flex min-w-0 flex-[1_1_12rem] flex-wrap items-center gap-x-2 gap-y-0.5">
        <span className="min-w-0 font-medium wrap-anywhere">{node.name}</span>
        <OnlineMark online={node.online} />
        <ReleaseLine node={node} />
      </span>
      {vaults.length === 0 ? (
        <span className="ms-auto text-muted-foreground text-xs">No vault</span>
      ) : (
        <ul aria-label={`${node.name}'s vaults`} className="ms-auto flex flex-wrap gap-1.5">
          {vaults.map((v) => (
            <li key={v}>
              <Badge variant="outline">{providerName(v)}</Badge>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

const NOTE = "max-w-[65ch] px-1 text-pretty text-muted-foreground text-sm";

/** Each node with its vaults, and how a node comes to offer one while none does. */
function NodesSection({ nodes }: { readonly nodes: readonly VaultNodeView[] }) {
  return (
    <section aria-labelledby="vault-nodes" className="flex flex-col gap-2">
      <h3 className={PART_HEADING} id="vault-nodes">
        Nodes
      </h3>
      {nodes.length === 0 ? (
        <p className={NOTE}>No node is enrolled yet.</p>
      ) : (
        <ul aria-label="Nodes" className={ROW_LIST}>
          {nodes.map((node) => (
            <NodeRow key={node.node} node={node} />
          ))}
        </ul>
      )}
      {nodes.some((n) => vaultCapabilities(n).length > 0) ? null : (
        <p className={NOTE}>
          A node offers a vault once <code className="font-mono">op</code> (1Password) or{" "}
          <code className="font-mono">bw</code> (Bitwarden) is installed and signed in there, on a
          Mac with Touch ID. It shows here within 5 minutes.
        </p>
      )}
    </section>
  );
}

/** The confirmation before a revoke: `grant` stays drawn while the dialog closes, `open` alone opens and closes it. */
function RevokeDialog({
  grant,
  open,
  onOpenChange,
  onRevoke,
}: {
  readonly grant: VaultGrantView | null;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly onRevoke: (grant: string) => void;
}) {
  const provider = grant === null ? "" : providerName(grant.provider);
  return (
    <AlertDialog onOpenChange={onOpenChange} open={open}>
      <AlertDialogContent size="sm">
        <AlertDialogHeader>
          <AlertDialogTitle>
            Revoke the {provider} grant on {grant?.node_name}?
          </AlertDialogTitle>
          <AlertDialogDescription>
            {grant?.node_name} drops its {provider} session now, and no agent can use this grant any
            more. An agent that needs it again asks again, and you approve again with Touch ID.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <Button
            onClick={() => {
              if (grant !== null) {
                onRevoke(grant.grant);
              }
              onOpenChange(false);
            }}
            variant="destructive"
          >
            Revoke
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

export function VaultPane() {
  const vault = useQuery(vaultQuery);
  const revoke = useRevokeVaultGrant();
  const [asking, setAsking] = useState<VaultGrantView | null>(null);
  const [confirming, setConfirming] = useState(false);
  const now = useNowEvery(AGE_STEP_MS);
  const data = vault.data;
  return (
    <div className="flex flex-col gap-4">
      <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
        An agent asks for a vault with <code className="font-mono">credential_grant</code>, for 1 to
        6 hours, and you approve it with Touch ID on the Mac node. The node signs in and keeps the
        session; agents get the values they use, never the password.
      </p>
      {vault.error === null ? null : (
        <Callout title="Vault not read" tone="fault">
          {messageOf(vault.error)}
        </Callout>
      )}
      {revoke.error === null ? null : (
        <Callout
          onDismiss={{ dismiss: () => revoke.reset(), label: "Dismiss" }}
          title="Grant not revoked"
          tone="fault"
        >
          {messageOf(revoke.error)}
        </Callout>
      )}
      {data === undefined ? (
        vault.error === null ? (
          <p className="text-muted-foreground text-sm">Reading the vault…</p>
        ) : null
      ) : (
        <>
          <section aria-labelledby="vault-grants" className="flex flex-col gap-2">
            <h3 className={PART_HEADING} id="vault-grants">
              Open grants
            </h3>
            {data.grants.length === 0 ? (
              <p className={NOTE}>
                No grant is open. One opens when you approve an agent's ask on a Mac node, and
                closes at its deadline or when you revoke it here.
              </p>
            ) : (
              <ul aria-label="Open grants" className={ROW_LIST}>
                {data.grants.map((grant) => (
                  <GrantRow
                    grant={grant}
                    key={grant.grant}
                    now={now}
                    onRevoke={() => {
                      setAsking(grant);
                      setConfirming(true);
                    }}
                    revoking={revoke.isPending && revoke.variables === grant.grant}
                  />
                ))}
              </ul>
            )}
          </section>
          <NodesSection nodes={data.nodes} />
        </>
      )}
      <RevokeDialog
        grant={asking}
        onOpenChange={setConfirming}
        onRevoke={(grant) => revoke.mutate(grant)}
        open={confirming}
      />
    </div>
  );
}
