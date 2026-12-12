import { type BulkTarget, useBulkTodoActions } from "@overlord/core/inbox/bulk";
import { useIsMobile } from "@/components/ui/use-mobile";
import { ActionGroups, PhoneMore, PrimaryPair } from "./actionGroups";
import { BulkPickers, BulkSubmenus } from "./pickers";

/**
 * The selection bar's actions on the chosen todos: the shared groups (Hand off, Postpone; Done, Cancelled, Stale,
 * Noise), then Priority and State as the rows' pickers offer them, all labelled. A phone has the width for Done and
 * Postpone and a More menu holding the rest. A todo an action would leave as it is gets no call (`bulkAct`), so no entry
 * is disabled here. With `all`, they act on every todo the view matches, `total` of them, read from overlordd when the
 * action runs.
 */
export function BulkTodoActions(target: BulkTarget) {
  const phone = useIsMobile();
  const { handlers, setLevel, setState } = useBulkTodoActions(target);
  if (phone) {
    return (
      <div className="flex items-center gap-1.5">
        <PrimaryPair handlers={handlers} />
        <PhoneMore handOff handlers={handlers}>
          <BulkSubmenus onLevel={setLevel} onState={setState} />
        </PhoneMore>
      </div>
    );
  }
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      <ActionGroups handlers={handlers} menuSide="top" />
      <span aria-hidden="true" className="mx-0.5 h-5 w-px shrink-0 bg-border" />
      <BulkPickers menuSide="top" onLevel={setLevel} onState={setState} />
    </div>
  );
}
