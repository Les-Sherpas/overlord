// Generated from contract/plugin/v1/manifest.schema.json by plugin-sdk/scripts/gen-types.ts. Do not edit.
// Regenerate with `just plugin-sdk-gen`.

/**
 * The icon names a screen's tab may show: lucide's, kebab-case. The tab strip is outside the sandbox, so a plugin names
 * one of these and never sends markup.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "IconName".
 */
export type IconName =
  | "activity"
  | "archive"
  | "bell"
  | "book-open"
  | "bookmark"
  | "bot"
  | "calendar"
  | "chart-bar"
  | "circle-check"
  | "clipboard-list"
  | "clock"
  | "code"
  | "compass"
  | "database"
  | "file-text"
  | "flag"
  | "folder"
  | "git-branch"
  | "git-pull-request"
  | "globe"
  | "hash"
  | "inbox"
  | "kanban"
  | "layers"
  | "layout-dashboard"
  | "lightbulb"
  | "list-checks"
  | "list-todo"
  | "message-square"
  | "newspaper"
  | "package"
  | "puzzle"
  | "search"
  | "settings"
  | "shield"
  | "sparkles"
  | "square-terminal"
  | "star"
  | "tag"
  | "target"
  | "timer"
  | "users"
  | "workflow"
  | "zap";
/**
 * Where a screen's tab sits: always in the strip, or opened from its **+** menu.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "Placement".
 */
export type Placement = "resident" | "launcher";
/**
 * How tall a screen's dashboard card is: the frame under the card's head, in CSS pixels.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "CardSize".
 */
export type CardSize = "s" | "m" | "l";
/**
 * What a plugin may be allowed to do.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "Permission".
 */
export type Permission =
  | {
      kind: "sessions.read";
    }
  | {
      kind: "transcript.read";
      sessions: TranscriptScope;
    }
  | {
      kind: "tickets.read";
    }
  | {
      kind: "pins.read";
    }
  | {
      kind: "pins.write";
    }
  | {
      kind: "asks.read";
    }
  | {
      kind: "todos.read";
    }
  | {
      kind: "artifacts.read";
    }
  | {
      kind: "ecluse.read";
    }
  | {
      kind: "github.read";
      owners: GithubOwners;
    }
  | {
      kind: "files.read";
      paths: string[];
    }
  | {
      kind: "network";
      origins: string[];
    }
  | {
      kind: "links";
      origins: string[];
    }
  | {
      kind: "chat.cite";
    };
/**
 * Which sessions `transcript.read` covers.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "TranscriptScope".
 */
export type TranscriptScope = "main" | "any";
/**
 * The GitHub owners whose account `github.read` may use: each named one, or every one.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "GithubOwners".
 */
export type GithubOwners = EveryOwner | string[];
/**
 * The one value `"any"` of `github.read`'s `owners`: every GitHub account Overlord has.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "EveryOwner".
 */
export type EveryOwner = "any";
/**
 * One setting a plugin declares, which Settings will draw (a later ticket). No secret kind: a plugin never holds a secret.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "SettingDecl".
 */
export type SettingDecl =
  | {
      type: "text";
      key: string;
      title: string;
      default?: string | null;
      /**
       * A regular expression the value must match.
       */
      pattern?: string | null;
      /**
       * The most characters.
       */
      max?: number | null;
      /**
       * The values Settings offers as the user types (contract 1.9).
       */
      suggest?: SettingSuggest | null;
    }
  | {
      type: "number";
      key: string;
      title: string;
      default?: number | null;
      min: number;
      max: number;
      step: number;
    }
  | {
      type: "switch";
      key: string;
      title: string;
      default?: boolean | null;
    }
  | {
      type: "choice";
      key: string;
      title: string;
      default?: string | null;
      /**
       * @minItems 1
       */
      options: [ChoiceOption, ...ChoiceOption[]];
    };
/**
 * Where Settings finds the values it offers for a [`SettingDecl::Text`] setting (contract 1.9). The field still takes any
 * value that fits the declaration; a suggestion that does not fit it is never offered.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "SettingSuggest".
 */
export type SettingSuggest = "github-projects";

/**
 * The Overlord block of a plugin's `plugin.json`, contract 1.
 */
export interface ManifestV1 {
  contract: ContractVersion;
  screens?: ScreenDecl[];
  /**
   * What the plugin asks to be allowed; the user's consent covers the whole set.
   */
  permissions?: Permission[];
  settings?: SettingDecl[];
}
/**
 * The contract version a plugin was written for.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "ContractVersion".
 */
export interface ContractVersion {
  major: number;
  minor: number;
}
/**
 * One dock screen a plugin adds.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "ScreenDecl".
 */
export interface ScreenDecl {
  /**
   * Unique within the plugin; the tab's key is `screen:<plugin id>/<screen id>`.
   */
  id: string;
  /**
   * The tab's label.
   */
  title: string;
  icon: IconName;
  /**
   * The screen's HTML file, relative to the plugin's root and inside its `web/` folder.
   */
  entry: string;
  placement: Placement;
  /**
   * The default position among plugin screens, after the core tabs; ties sort by title.
   */
  order?: number;
  /**
   * The screen may take the dock's Full screen.
   */
  fill?: boolean;
  /**
   * The screen also shows as a card of the dashboard, drawn at this size (contract 1.5).
   */
  card?: CardDecl | null;
}
/**
 * A screen that also draws as a card of the dashboard (contract 1.5; size `l` 1.6): the same entry, told
 * `surface: "card"` in `init`.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "CardDecl".
 */
export interface CardDecl {
  size: CardSize;
}
/**
 * One choice of a [`SettingDecl::Choice`] setting.
 *
 * This interface was referenced by `ManifestV1`'s JSON-Schema
 * via the `definition` "ChoiceOption".
 */
export interface ChoiceOption {
  value: string;
  label: string;
}
