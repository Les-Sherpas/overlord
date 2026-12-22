import {
  accountIds,
  arrangedRows,
  dropIndex,
  type MimicAccountRow,
  type MimicAccounts,
  movedTo,
} from "@overlord/core/usage/accounts";
import { type KeyboardEvent, type PointerEvent, useLayoutEffect, useRef, useState } from "react";

/** How a row is moved: dragged by its handle, or the handle focused and moved with the arrow keys. */
export interface RowMove {
  readonly onPointerDown: (e: PointerEvent<HTMLButtonElement>) => void;
  readonly onKeyDown: (e: KeyboardEvent<HTMLButtonElement>) => void;
}

function useAccountDrag(read: readonly MimicAccountRow[], accounts: MimicAccounts) {
  // A row being dragged: the order it would drop into, over Mimic's, so a refresh meanwhile cannot snap it back.
  const [drag, setDrag] = useState<{
    readonly id: string;
    readonly order: readonly string[];
    readonly pointerId: number;
  } | null>(null);
  const rows = arrangedRows(read, drag?.order ?? accounts.order, accounts.labels);
  const ids = accountIds(rows);
  const list = useRef<HTMLUListElement>(null);
  if (drag !== null && (ids.length < 2 || !ids.includes(drag.id))) {
    setDrag(null);
  }
  const cancelDrag = (e: PointerEvent<HTMLUListElement>) => {
    if (drag?.pointerId === e.pointerId) {
      setDrag(null);
    }
  };
  const listMove = {
    onLostPointerCapture: (e: PointerEvent<HTMLUListElement>) => {
      if (e.target === e.currentTarget) {
        cancelDrag(e);
      }
    },
    onPointerCancel: cancelDrag,
    onPointerMove: (e: PointerEvent<HTMLUListElement>) => {
      if (drag === null || drag.pointerId !== e.pointerId) {
        return;
      }
      const others = [...e.currentTarget.querySelectorAll<HTMLElement>("li[data-account-id]")]
        .filter((li) => li.dataset.accountId !== drag.id)
        .map((li) => li.getBoundingClientRect());
      const order = movedTo(ids, drag.id, dropIndex(e.clientY, others));
      if (order !== ids) {
        setDrag({ ...drag, order });
      }
    },
    onPointerUp: (e: PointerEvent<HTMLUListElement>) => {
      if (drag === null || drag.pointerId !== e.pointerId) {
        return;
      }
      setDrag(null);
      const before = accountIds(arrangedRows(read, accounts.order, accounts.labels));
      if (ids.some((id, i) => id !== before[i])) {
        accounts.reorder(ids);
      }
    },
  };
  const beginDrag = (id: string, e: PointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0 || drag !== null) {
      return;
    }
    // Capture on the list: the handle can move in the DOM when its row changes position, losing capture.
    list.current?.setPointerCapture(e.pointerId);
    setDrag({ id, order: ids, pointerId: e.pointerId });
  };
  return { beginDrag, dragging: drag?.id ?? null, ids, list, listMove, rows };
}

/**
 * The accounts in the order they show (`read`, Mimic's, arranged by the owner's order), and how a row moves: dragged by
 * its handle, or stepped with the arrow keys, its handle keeping the focus and the move said in `moved`.
 */
export function useAccountMoves(read: readonly MimicAccountRow[], accounts: MimicAccounts) {
  const { beginDrag, dragging, ids, list, listMove, rows } = useAccountDrag(read, accounts);
  const keyMoved = useRef<string | null>(null);
  const [moved, setMoved] = useState("");
  // Moving a focused row in the DOM can lose focus. Restore focus to the handle just moved with a key.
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
          setMoved(`${row.label} moved to ${next.indexOf(id) + 1} of ${next.length}.`);
          accounts.reorder(next);
        }
      },
      onPointerDown: (e) => beginDrag(id, e),
    };
  };
  return { dragging, ids, list, listMove, moved, moveOf, rows };
}
