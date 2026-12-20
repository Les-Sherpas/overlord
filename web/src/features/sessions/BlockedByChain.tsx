import type { BlockedBy } from "@overlord/api/client/types.gen";
import { Tip } from "@/components/atoms/Tooltip";

/**
 * The line a row's status cell shows under its status when its merge slot waits behind others through the `depends`
 * its session named: `behind #959 (recordings-to-gcs: no PR for 3h 10m)`, each slot of the chain nearest first, with
 * the ticket it is for and why it has not merged. Empty for an empty chain.
 */
export function blockedByText(chain: readonly BlockedBy[]): string {
  if (chain.length === 0) {
    return "";
  }
  return `behind ${chain.map((b) => `#${b.slot} (${b.slug}: ${b.reason})`).join(", ")}`;
}

/** {@link blockedByText} as a muted line; nothing when the row's slot waits behind no slot. */
export function BlockedByChain({ chain }: { readonly chain: readonly BlockedBy[] | undefined }) {
  if (chain === undefined || chain.length === 0) {
    return null;
  }
  const text = blockedByText(chain);
  return (
    <Tip text={text}>
      <span
        className="line-clamp-2 max-w-full min-w-0 text-xs text-muted-foreground [overflow-wrap:anywhere]"
        data-slot="blocked-by-chain"
      >
        {text}
      </span>
    </Tip>
  );
}
