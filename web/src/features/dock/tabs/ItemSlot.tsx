import { type ItemKind, itemTabOf } from "@overlord/core/dock/state";
import { type ReactNode, useEffect, useEffectEvent, useRef } from "react";
import { createPortal } from "react-dom";
import { useDockItemsOrNull } from "../DockProvider";

/**
 * A list page's hand-off to the dock: the row it has open (`selected`, the URL's) is an item with a tab in the right
 * zone, and `children` (that item's panel) are drawn in the tab's body. The page keeps owning the data, so the panel's
 * live changes need no second copy. A row that becomes selected opens its tab, or shows it when open already, and
 * unfolds the dock; a tab shown selects its row (`select`); a selection cleared closes its tab; a tab closed from the
 * strip clears the selection when it is that row's (`close`). Leaving the page closes its tabs. Outside the shell (a
 * story, a test of the page) the children draw in place.
 */
export function ItemSlot({
  kind,
  selected,
  title,
  replaces,
  channels = [],
  select,
  close,
  children,
}: {
  readonly kind: ItemKind;
  /** The open row's id; null when none is. */
  readonly selected: string | null;
  /** The open row's title, its tab's name. */
  readonly title: string;
  /** An identity the page already replaced in place; do not reveal its tab as a new selection. */
  readonly replaces?: string | undefined;
  /** The sources the item cites: its tab's icon. */
  readonly channels?: readonly string[];
  /** Selects row `id` (a tab of this kind was shown). */
  readonly select: (id: string) => void;
  /** Clears the selection (the selected row's tab was closed). */
  readonly close: () => void;
  readonly children: ReactNode;
}) {
  const items = useDockItemsOrNull();
  const opened = useRef<string | null>(null);
  const onSelect = useEffectEvent((id: string) => select(id));
  const onClose = useEffectEvent((id: string) => {
    if (id === selected) {
      close();
    }
  });
  const channelsKey = channels.join("\n");
  const inShell = items !== null;
  const register = items?.register;
  const drop = items?.drop;
  useEffect(() => register?.(kind, { close: onClose, select: onSelect }), [register, kind]);
  useEffect(
    () => () => {
      // The selected row has no tab after cleanup, including during StrictMode's effect replay.
      opened.current = null;
      drop?.(kind);
    },
    [drop, kind],
  );
  // Effect events read the dock's latest calls, so the effect below runs on the row's changes alone, never on the dock's.
  const sync = useEffectEvent((id: string, open: boolean) => {
    const item = { channels, id, key: itemTabOf(kind, id), kind, title };
    if (open) {
      items?.open(item);
    } else {
      items?.sync(item);
    }
  });
  const closeTab = useEffectEvent((id: string) => items?.close(itemTabOf(kind, id)));
  // biome-ignore lint/correctness/useExhaustiveDependencies: a changed title or icon set refreshes the open tab; the effect event reads them.
  useEffect(() => {
    const before = opened.current;
    opened.current = selected;
    if (!inShell) {
      return;
    }
    if (selected !== null) {
      sync(selected, selected !== before && replaces !== before);
    } else if (before !== null) {
      closeTab(before);
    }
  }, [selected, title, channelsKey, inShell, drop, kind, replaces]);
  if (items === null) {
    return children;
  }
  const host = selected === null ? undefined : items.hosts.get(itemTabOf(kind, selected));
  return host === undefined ? null : createPortal(children, host);
}
