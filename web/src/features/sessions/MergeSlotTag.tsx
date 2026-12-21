import { Badge } from "@/components/atoms/Badge";

/**
 * A merge slot's number as a neutral square tag, `slot #88`: beside a pull request's number (a primary link) it reads
 * as the other kind of number at a glance, by its border and its word, not only its colour. A screen reader hears
 * "merge slot #88". Mono and tabular, so slot numbers align like the pull requests' do.
 */
export function MergeSlotTag({ number }: { readonly number: string }) {
  return (
    <Badge className="tabular-nums" data-slot="merge-slot" font="mono" variant="outline">
      <span aria-hidden="true" className="text-subtle-foreground">
        slot
      </span>
      <span className="sr-only">merge slot </span>
      {number}
    </Badge>
  );
}
