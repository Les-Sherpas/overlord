/**
 * The screens of the plugins overlordd loaded, as the dock lists them: only a plugin whose manifest is ok, that is enabled
 * and shown in the workspace contributes, and none while the workspace's plugin screens are off, and each screen becomes
 * an entry keyed `screen:<plugin id>/<screen id>`. A screen that declares a `card` is also an entry of `cards`, which the
 * dashboard draws. Pure: the dock's state reads it, nothing here reads storage or the DOM.
 */
import type {
  CardDecl,
  GrantState,
  IconName,
  Permission,
  PluginsView,
  ScreenView,
} from "@overlord/api/client/types.gen";

export type ScreenEntry = {
  readonly key: `screen:${string}`;
  readonly pluginId: string;
  readonly version: string;
  readonly screenId: string;
  readonly title: string;
  readonly icon: IconName;
  readonly placement: ScreenView["placement"];
  readonly order: number;
  readonly fill: boolean;
  /** Set when the screen also shows as a dashboard card: its size. */
  readonly card: CardDecl | null;
  readonly grant: GrantState;
  readonly permissions: readonly Permission[];
};

export type ScreenRegistry = {
  /** Resident screens: in the strip at all times, in the user's order, then the plugin's, then by title. */
  readonly resident: readonly ScreenEntry[];
  /** Launcher screens, by the plugin's order then title; the strip shows the ones the user opened. */
  readonly launcher: readonly ScreenEntry[];
  /** Screens that opted in as dashboard cards, by the plugin's order then title. */
  readonly cards: readonly ScreenEntry[];
  readonly byKey: ReadonlyMap<ScreenEntry["key"], ScreenEntry>;
};

export function screenKeyOf(pluginId: string, screenId: string): ScreenEntry["key"] {
  return `screen:${pluginId}/${screenId}`;
}

function byOrderThenTitle(a: ScreenEntry, b: ScreenEntry): number {
  return a.order - b.order || (a.title < b.title ? -1 : a.title > b.title ? 1 : 0);
}

/** The registry of `view`'s loadable screens; `userOrder` is the keys the user put the resident screens in, first. */
export function screenRegistry(
  view: PluginsView | undefined,
  userOrder: readonly string[],
): ScreenRegistry {
  const entries = (view?.plugins_enabled ? view.plugins : [])
    .filter((plugin) => plugin.enabled && plugin.shown && plugin.state.kind === "ok")
    .flatMap((plugin) =>
      plugin.screens.map((screen) => ({
        card: screen.card ?? null,
        fill: screen.fill,
        grant: plugin.grant,
        icon: screen.icon,
        key: screenKeyOf(plugin.id, screen.id),
        order: screen.order,
        permissions: plugin.permissions,
        pluginId: plugin.id,
        version: plugin.version,
        placement: screen.placement,
        screenId: screen.id,
        title: screen.title,
      })),
    );
  const position = (key: string) => {
    const at = userOrder.indexOf(key);
    return at === -1 ? Number.POSITIVE_INFINITY : at;
  };
  const resident = entries
    .filter((entry) => entry.placement === "resident")
    .toSorted((a, b) => position(a.key) - position(b.key) || byOrderThenTitle(a, b));
  const launcher = entries
    .filter((entry) => entry.placement === "launcher")
    .toSorted(byOrderThenTitle);
  const cards = entries.filter((entry) => entry.card !== null).toSorted(byOrderThenTitle);
  return { byKey: new Map(entries.map((entry) => [entry.key, entry])), cards, launcher, resident };
}
