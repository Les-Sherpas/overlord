import {
  accountIds,
  arrangedRows,
  dropIndex,
  type MimicAccountRow,
  type MimicAccounts,
  movedTo,
} from "@overlord/core/usage/accounts";
import { type KeyboardEvent, type PointerEvent, useLayoutEffect, useRef, useState } from "react";
import { usageText } from "./usage.i18n";

/** How a row is moved: dragged by its handle, or the handle focused and moved with the arrow keys. */
export interface RowMove {
  readonly onPointerDown: (e: PointerEvent<HTMLButtonElement>) => void;
  readonly onPointerMove: (e: PointerEvent<HTMLButtonElement>) => void;
  readonly onPointerUp: () => void;
  readonly onPointerCancel: () => void;
  readonly onKeyDown: (e: KeyboardEvent<HTMLButtonElement>) => void;
}

/**
 * The accounts in the order they show (`read`, Mimic's, arranged by the owner's order), and how a row moves: dragged by
 * its handle, or stepped with the arrow keys, its handle keeping the focus and the move said in `moved`.
 */
export function useAccountMoves(read: readonly MimicAccountRow[], accounts: MimicAccounts) {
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
          setMoved(
            usageText("moved", {
              count: next.length,
              label: row.label,
              position: next.indexOf(id) + 1,
            }),
          );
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
