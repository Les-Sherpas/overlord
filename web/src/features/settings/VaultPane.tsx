/**
 * Settings → Vault: the windows open now on the vault nodes' password managers, the items agents asked the nodes to
 * create (`create_credential`, each approved with Touch ID on the Mac), then each node with the vaults it can open,
 * whether it is online, the release it runs and its move to the central's release. An agent opens a window with
 * `unlock_vault`; the user unlocks it with Touch ID on the Mac's vault node (or over SSH with no Mac online, where the
 * server's SSH fallback is set up), and the node signs in and holds the session.
 * Nothing here takes a password.
 */

import { messageOf } from "@overlord/api/errors";
import {
  type VaultNodeView,
  type VaultWindowView,
  type VaultWriteView,
  vaultCapabilities,
  vaultQuery,
} from "@overlord/api/vault";
import { AGE_STEP_MS, useNow, useNowEvery } from "@overlord/core/now";
import { agoPast, clockTime, MINUTE_MS, msOf } from "@overlord/core/time";
import { useQuery } from "@tanstack/react-query";
import { Badge } from "@/components/atoms/Badge";
import { SectionHeading } from "@/components/atoms/SectionHeading";
import { StatusDot } from "@/components/atoms/StatusDot";
import { Callout } from "@/components/molecules/Callout";
import { LIST_ITEM, ROW_LIST } from "./Row";

/** Each password manager's name as its maker writes it; a capability this page does not know reads as sent. */
const PROVIDER_NAMES: Readonly<Record<string, string>> = {
  "1password": "1Password",
  bitwarden: "Bitwarden",
};

function providerName(provider: string): string {
  return PROVIDER_NAMES[provider] ?? provider;
}

const HOUR_MINUTES = 60;

/** What is left of a window, in hours and minutes (`1h 5m left`); one past its deadline is closing on its node. */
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

function WindowCountdown({ until }: { readonly until: number }) {
  const now = useNow();
  return <span className="font-medium">{timeLeft(until, now)}</span>;
}

/** How a window opened, as the user did it. */
const VIA_NAMES: Readonly<Record<VaultWindowView["via"], string>> = {
  biometric: "Touch ID",
  password: "the Mac's password sheet",
  ssh: "an SSH login",
};

function WindowRow({ window, now }: { readonly window: VaultWindowView; readonly now: number }) {
  const until = msOf(window.until_ts);
  return (
    <li className={LIST_ITEM}>
      <div className="flex min-w-0 flex-[1_1_16rem] flex-col gap-0.5">
        <span className="flex flex-wrap items-baseline gap-x-2">
          <span className="font-medium">{providerName(window.provider)}</span>
          <span className="text-muted-foreground text-xs">on {window.node_name}</span>
        </span>
        {/* The agent's own words: they may hold a path or a URL with no break in it. */}
        {window.reason === null ? null : (
          <span className="max-w-measure text-pretty wrap-anywhere">{window.reason}</span>
        )}
        <span className="text-muted-foreground text-xs">
          {window.opened_by === null ? null : (
            <>
              Asked by <span className="font-mono">{window.opened_by}</span>
              {" · "}
            </>
          )}
          opened with {VIA_NAMES[window.via]} {agoPast(msOf(window.opened_ts), now)}
        </span>
      </div>
      <span className="ms-auto flex flex-col items-end text-xs tabular-nums">
        <WindowCountdown until={until} />
        <span className="text-muted-foreground">
          until <time dateTime={new Date(until).toISOString()}>{clockTime(until)}</time>
        </span>
      </span>
    </li>
  );
}

/** Online or offline as a dot told apart by fill as well as colour, with the word beside it for every reader. */
function OnlineMark({ online }: { readonly online: boolean }) {
  return (
    <span className="inline-flex items-center gap-1.5 font-normal text-muted-foreground text-xs">
      <StatusDot tone={online ? "ok" : "hollow"} />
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
        <span className="max-w-measure text-pretty text-warn wrap-anywhere">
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
    <li className={LIST_ITEM}>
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

const NOTE = "max-w-measure px-1 text-pretty text-muted-foreground text-sm";

/** How an item creation ended, as a dot and a word. */
const OUTCOMES: Readonly<
  Record<
    VaultWriteView["outcome"],
    { readonly tone: "destructive" | "ok" | "warn"; readonly word: string }
  >
> = {
  error: { tone: "destructive", word: "Failed" },
  ok: { tone: "ok", word: "Created" },
  refused: { tone: "warn", word: "Refused" },
};

function WriteRow({ write, now }: { readonly write: VaultWriteView; readonly now: number }) {
  const at = msOf(write.ts);
  const outcome = OUTCOMES[write.outcome];
  const title = write.title || "Untitled item";
  const where = [
    write.provider === null ? null : providerName(write.provider),
    write.vault === null ? null : `vault ${write.vault}`,
  ].filter((part) => part !== null);
  return (
    <li className={LIST_ITEM}>
      <div className="flex min-w-0 flex-[1_1_16rem] flex-col gap-0.5">
        <span className="flex flex-wrap items-baseline gap-x-2">
          {/* The agent's own title: it may hold a URL with no break in it. */}
          <span className="min-w-0 font-medium wrap-anywhere">{title}</span>
          {where.length === 0 ? null : (
            <span className="text-muted-foreground text-xs">{where.join(" ")}</span>
          )}
        </span>
        {write.fields.length === 0 ? null : (
          <ul aria-label={`${title}'s fields`} className="flex flex-wrap gap-1.5">
            {write.fields.map((label, i) => (
              // Two fields may share a label.
              // biome-ignore lint/suspicious/noArrayIndexKey: the labels are the row's, in order, never reordered.
              <li key={`${i}/${label}`}>
                <Badge font="mono" variant="outline">
                  {label}
                </Badge>
              </li>
            ))}
          </ul>
        )}
        <span className="text-muted-foreground text-xs">
          Asked by{" "}
          {write.session === null ? "you" : <span className="font-mono">{write.session}</span>}
          {write.tickets.length === 0 ? null : (
            <>
              {" for "}
              <span className="font-mono">{write.tickets.join(", ")}</span>
            </>
          )}
          {write.node === null ? null : ` · on ${write.node}`}
        </span>
        {write.outcome === "ok" || write.error === null ? null : (
          // The node's own words: a path or a URL may have no break in it.
          <span
            className={`max-w-measure text-pretty text-xs wrap-anywhere ${write.outcome === "refused" ? "text-warn" : "text-destructive"}`}
          >
            {write.error}
          </span>
        )}
      </div>
      <span className="ms-auto flex flex-col items-end text-xs tabular-nums">
        <span className="inline-flex items-center gap-1.5 font-medium">
          <StatusDot tone={outcome.tone} />
          {outcome.word}
        </span>
        <span className="text-muted-foreground">
          {agoPast(at, now)} · <time dateTime={new Date(at).toISOString()}>{clockTime(at)}</time>
        </span>
      </span>
    </li>
  );
}

/** The items agents asked the vault nodes to create, newest first, each with how it ended. */
function WritesSection({
  writes,
  now,
}: {
  readonly writes: readonly VaultWriteView[];
  readonly now: number;
}) {
  return (
    <section aria-labelledby="vault-writes" className="flex flex-col gap-2">
      <SectionHeading as="h3" className="px-1" size="2xs" tracking="wide" id="vault-writes">
        Items created
      </SectionHeading>
      {writes.length === 0 ? (
        <p className={NOTE}>
          No item yet. Agents file items with <code className="font-mono">create_credential</code>,
          and each one needs your Touch ID on the Mac.
        </p>
      ) : (
        <ul aria-label="Items created" className={ROW_LIST}>
          {writes.map((write, i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: rows have no id; the list is newest first and only grows at its head between reads.
            <WriteRow key={`${write.ts}/${i}`} now={now} write={write} />
          ))}
        </ul>
      )}
    </section>
  );
}

/** Each node with its vaults, and how a node comes to offer one while none does. */
function NodesSection({ nodes }: { readonly nodes: readonly VaultNodeView[] }) {
  return (
    <section aria-labelledby="vault-nodes" className="flex flex-col gap-2">
      <SectionHeading as="h3" className="px-1" size="2xs" tracking="wide" id="vault-nodes">
        Nodes
      </SectionHeading>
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
          A vault node offers its vaults once{" "}
          <code className="font-mono">overlord-mac-node vault setup</code> has run on the Mac, or
          once the server's SSH fallback is set up. It shows here within 5 minutes.
        </p>
      )}
    </section>
  );
}

export function VaultPane() {
  const vault = useQuery(vaultQuery);
  const now = useNowEvery(AGE_STEP_MS);
  const data = vault.data;
  return (
    <div className="flex flex-col gap-4">
      <p className="max-w-measure text-pretty text-muted-foreground text-sm">
        An agent opens a vault's window with <code className="font-mono">unlock_vault</code>, for 30
        minutes to 6 hours, and you unlock it with Touch ID on the Mac's vault node, or, where the
        server's SSH fallback is set up, over SSH with your master password when no Mac is online.
        The node signs in and keeps the session; agents get the values they use, never the password.
      </p>
      {vault.error === null ? null : (
        <Callout title="Vault not read" tone="fault">
          {messageOf(vault.error)}
        </Callout>
      )}
      {data === undefined ? (
        vault.error === null ? (
          <p className="text-muted-foreground text-sm">Reading the vault…</p>
        ) : null
      ) : (
        <>
          <section aria-labelledby="vault-windows" className="flex flex-col gap-2">
            <SectionHeading as="h3" className="px-1" size="2xs" tracking="wide" id="vault-windows">
              Open windows
            </SectionHeading>
            {data.windows.length === 0 ? (
              <p className={NOTE}>
                No window is open. One opens when you unlock an agent's ask on the vault node, and
                closes at its deadline or when it is locked.
              </p>
            ) : (
              <ul aria-label="Open windows" className={ROW_LIST}>
                {data.windows.map((window) => (
                  <WindowRow key={`${window.node}/${window.provider}`} now={now} window={window} />
                ))}
              </ul>
            )}
          </section>
          <WritesSection now={now} writes={data.writes} />
          <NodesSection nodes={data.nodes} />
        </>
      )}
    </div>
  );
}
