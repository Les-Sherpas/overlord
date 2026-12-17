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
import { MainModel } from "@overlord/core/settings/control";
import { agoPast, clockTime, MINUTE_MS, msOf } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { type ReactNode, useContext, useState } from "react";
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
import { LIST_ITEM, PART_HEADING, ROW_LIST } from "./Row";
import { vaultPaneText } from "./VaultPane.i18n";

/** Each password manager's name as its maker writes it; a capability this page does not know reads as sent. */
const PROVIDER_NAMES: Readonly<Record<string, string>> = {
  "1password": "1Password",
  // i18n-ignore: a brand
  bitwarden: "Bitwarden",
};

const code = (inner: ReactNode) => <code className="font-mono">{inner}</code>;

function providerName(provider: string): string {
  return PROVIDER_NAMES[provider] ?? provider;
}

const HOUR_MINUTES = 60;

/** What is left of a grant, in hours and minutes (`1h 5m left`); one past its deadline is closing on its node. */
export function timeLeft(untilMs: number, now: number): string {
  const minutes = Math.floor((untilMs - now) / MINUTE_MS);
  if (untilMs <= now) {
    return vaultPaneText("closing");
  }
  if (minutes < 1) {
    return vaultPaneText("underMinute");
  }
  const hours = Math.floor(minutes / HOUR_MINUTES);
  const rest = minutes % HOUR_MINUTES;
  return hours === 0
    ? vaultPaneText("minutesLeft", { minutes: rest })
    : vaultPaneText("hoursLeft", { hours, minutes: rest });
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
  const provider = providerName(grant.provider);
  return (
    <li className={LIST_ITEM}>
      <div className="flex min-w-0 flex-[1_1_16rem] flex-col gap-0.5">
        <span className="flex flex-wrap items-baseline gap-x-2">
          <span className="font-medium">{provider}</span>
          <span className="text-muted-foreground text-xs">
            {vaultPaneText("on", { node: grant.node_name })}
          </span>
        </span>
        {/* The agent's own words: they may hold a path or a URL with no break in it. */}
        <span className="max-w-[65ch] text-pretty wrap-anywhere">{grant.reason}</span>
        <span className="text-muted-foreground text-xs">
          {vaultPaneText.rich("askedBy", {
            ago: agoPast(msOf(grant.opened_ts), now),
            session: () => <span className="font-mono">{grant.session}</span>,
          })}
        </span>
      </div>
      <div className="ms-auto flex items-center gap-3">
        <span className="flex flex-col items-end text-xs tabular-nums">
          <span className="font-medium">{timeLeft(until, now)}</span>
          <span className="text-muted-foreground">
            {vaultPaneText.rich("until", {
              time: () => <time dateTime={new Date(until).toISOString()}>{clockTime(until)}</time>,
            })}
          </span>
        </span>
        <Button
          aria-label={vaultPaneText("revokeLabel", { node: grant.node_name, provider })}
          disabled={revoking}
          onClick={onRevoke}
          size="sm"
          variant="outline"
        >
          {vaultPaneText(revoking ? "revoking" : "revoke")}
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
      {vaultPaneText(online ? "online" : "offline")}
    </span>
  );
}

/**
 * The release a node runs and its move to the central's: a node follows the central's release by itself, and takes
 * no session while it runs another.
 */
function ReleaseLine({ node }: { readonly node: VaultNodeView }) {
  const { vocab } = useContext(MainModel);
  const { upgrade, version } = node;
  if (version === null && upgrade === null) {
    return null;
  }
  const move =
    upgrade === null
      ? node.on_central_release
        ? null
        : vaultPaneText("movesToCentral")
      : upgrade.state === "installing"
        ? vaultPaneText("installing", { version: upgrade.version })
        : upgrade.state === "restarting"
          ? vaultPaneText("restarting", {
              sessions: word(vocab, "session", { many: true }),
              version: upgrade.version,
            })
          : null;
  return (
    <span className="flex basis-full flex-col gap-0.5 text-muted-foreground text-xs">
      <span>
        {version === null ? vaultPaneText("releaseUnknown") : vaultPaneText("release", { version })}
        {move === null ? null : ` · ${move}`}
      </span>
      {upgrade?.state === "failed" ? (
        // The node's own words: a URL or a path may have no break in it.
        <span className="max-w-[65ch] text-pretty text-warn wrap-anywhere">
          {vaultPaneText("couldNotMove", {
            detail: upgrade.detail ?? vaultPaneText("noDetail"),
            session: word(vocab, "session"),
            version: upgrade.version,
          })}
        </span>
      ) : null}
    </span>
  );
}

function NodeRow({ node }: { readonly node: VaultNodeView }) {
  const vaults = vaultCapabilities(node);
  return (
    <li className={LIST_ITEM}>
      <span className="flex min-w-0 flex-[1_1_12rem] flex-wrap items-center gap-x-2 gap-y-0.5">
        <span className="min-w-0 font-medium wrap-anywhere">{node.name}</span>
        <OnlineMark online={node.online} />
        <ReleaseLine node={node} />
      </span>
      {vaults.length === 0 ? (
        <span className="ms-auto text-muted-foreground text-xs">{vaultPaneText("noVault")}</span>
      ) : (
        <ul
          aria-label={vaultPaneText("nodeVaults", { name: node.name })}
          className="ms-auto flex flex-wrap gap-1.5"
        >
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
        {vaultPaneText("nodes")}
      </h3>
      {nodes.length === 0 ? (
        <p className={NOTE}>{vaultPaneText("noNode")}</p>
      ) : (
        <ul aria-label={vaultPaneText("nodes")} className={ROW_LIST}>
          {nodes.map((node) => (
            <NodeRow key={node.node} node={node} />
          ))}
        </ul>
      )}
      {nodes.some((n) => vaultCapabilities(n).length > 0) ? null : (
        <p className={NOTE}>{vaultPaneText.rich("offersVault", { code })}</p>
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
            {vaultPaneText("revokeTitle", { node: grant?.node_name ?? "", provider })}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {vaultPaneText("revokeDescription", { node: grant?.node_name ?? "", provider })}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{vaultPaneText("cancel")}</AlertDialogCancel>
          <Button
            onClick={() => {
              if (grant !== null) {
                onRevoke(grant.grant);
              }
              onOpenChange(false);
            }}
            variant="destructive"
          >
            {vaultPaneText("revoke")}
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
        {vaultPaneText.rich("intro", { code })}
      </p>
      {vault.error === null ? null : (
        <Callout title={vaultPaneText("notRead")} tone="fault">
          {messageOf(vault.error)}
        </Callout>
      )}
      {revoke.error === null ? null : (
        <Callout
          onDismiss={{ dismiss: () => revoke.reset(), label: vaultPaneText("dismiss") }}
          title={vaultPaneText("grantNotRevoked")}
          tone="fault"
        >
          {messageOf(revoke.error)}
        </Callout>
      )}
      {data === undefined ? (
        vault.error === null ? (
          <p className="text-muted-foreground text-sm">{vaultPaneText("reading")}</p>
        ) : null
      ) : (
        <>
          <section aria-labelledby="vault-grants" className="flex flex-col gap-2">
            <h3 className={PART_HEADING} id="vault-grants">
              {vaultPaneText("openGrants")}
            </h3>
            {data.grants.length === 0 ? (
              <p className={NOTE}>{vaultPaneText("noGrant")}</p>
            ) : (
              <ul aria-label={vaultPaneText("openGrants")} className={ROW_LIST}>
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
