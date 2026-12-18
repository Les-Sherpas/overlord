import type { DashboardItem } from "@overlord/core/dashboard/items";
import { askIsStale, excerpt } from "@overlord/core/notes/lists";
import { Age } from "@/components/atoms/Age";
import { Button } from "@/components/atoms/Button";
import { QuestionRowShell } from "@/components/molecules/QuestionRowShell";
import { CiteItem } from "@/features/dashboard/CiteItem";

/** What an approval row needs: its words, its answer state and the two answers. */
export type ApprovalRowProps = {
  readonly asker: string;
  readonly item: DashboardItem;
  readonly requested: string | null;
  readonly now: number;
  readonly approveLabel: string;
  readonly deciding: boolean;
  readonly failure: string | null;
  readonly onApprove: () => void;
  readonly onDeny: () => void;
  readonly command: string;
  readonly deniable?: boolean;
};

/** A waiting approval: the exact call is the cited item's facts; Approve and Deny as in the card. */
export function ApprovalRow({
  asker,
  item,
  requested,
  now,
  approveLabel,
  deciding,
  failure,
  onApprove,
  onDeny,
  command,
  deniable = true,
}: ApprovalRowProps) {
  const short = excerpt(item.title);
  return (
    <QuestionRowShell
      age={
        <Age
          at={requested}
          now={now}
          stale={requested !== null && askIsStale({ created: requested }, now)}
          verb="asked"
        />
      }
      asker={asker}
      detail={command}
      failure={failure === null ? null : `Your answer didn't land: ${failure}`}
      summary={item.title}
    >
      <Button
        aria-label={`${approveLabel}: ${short}`}
        disabled={deciding}
        onClick={onApprove}
        size="xs"
        variant="outline"
      >
        {approveLabel}
      </Button>
      {deniable ? (
        <Button
          aria-label={`Deny: ${short}`}
          disabled={deciding}
          onClick={onDeny}
          size="xs"
          variant="outline"
        >
          Deny
        </Button>
      ) : null}
      <CiteItem item={item} />
    </QuestionRowShell>
  );
}
