// Generated from contract/plugin/v1/bridge.schema.json by plugin-sdk/scripts/gen-types.ts. Do not edit.
// Regenerate with `just plugin-sdk-gen`.

/**
 * A frame the screen posts to the host.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginBridgeToHost".
 */
export type PluginBridgeToHost =
  | {
      kind: "ready";
      /**
       * The bridge version: 1.
       */
      v: number;
      token: string;
    }
  | {
      kind: "key";
      v: number;
      token: string;
      key: PluginKey;
    }
  | {
      kind: "action";
      v: number;
      token: string;
      /**
       * Echoed in the `result` frame that answers it.
       */
      id: number;
      action: PluginBridgeAction;
    }
  | {
      kind: "subscribe";
      v: number;
      token: string;
      /**
       * Echoed in the `result` frame that answers it.
       */
      id: number;
      topics: PluginTopic[];
    }
  | {
      kind: "call";
      v: number;
      token: string;
      /**
       * Echoed in the `result` frame that answers it.
       */
      id: number;
      op: PluginOperation;
      /**
       * The operation's parameters: an object, checked by the host against the operation's schema.
       */
      params: {
        [k: string]: unknown | undefined;
      };
    }
  | {
      kind: "follow";
      v: number;
      token: string;
      /**
       * Echoed in the `result` frame that answers it.
       */
      id: number;
      session: string;
      after: string;
    };
/**
 * What a screen asks the host to do, with nothing returned but an acknowledgement.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginBridgeAction".
 */
export type PluginBridgeAction =
  | {
      a: "setBadge";
      count?: number | null;
      /**
       * What the count counts, e.g. "pages wait on you".
       */
      label: string;
    }
  | {
      a: "setSubtitle";
      text?: string | null;
    }
  | {
      a: "openUrl";
      url: string;
    }
  | {
      a: "openArtifact";
      id: string;
    }
  | {
      a: "openSettings";
    }
  | {
      a: "cite";
      /**
       * The row's handle within the screen: letters, digits, `.`, `_`, `:` and `-`.
       */
      ref: string;
      /**
       * One line naming the row, as the user sees it.
       */
      title: string;
      /**
       * The row's facts as the user sees them, one per line, quoted under the title.
       *
       * @maxItems 20
       */
      facts:
        | []
        | [string]
        | [string, string]
        | [string, string, string]
        | [string, string, string, string]
        | [string, string, string, string, string]
        | [string, string, string, string, string, string]
        | [string, string, string, string, string, string, string]
        | [string, string, string, string, string, string, string, string]
        | [string, string, string, string, string, string, string, string, string]
        | [string, string, string, string, string, string, string, string, string, string]
        | [string, string, string, string, string, string, string, string, string, string, string]
        | [
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
          ]
        | [
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
          ]
        | [
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
          ]
        | [
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
          ]
        | [
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
          ]
        | [
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
          ]
        | [
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
          ]
        | [
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
          ]
        | [
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
            string,
          ];
    };
/**
 * A live signal a screen may subscribe to (README section 6): the reads it makes are stale. A topic carries no data, so
 * the screen reads again through `call`. The topics of one plugin's own storage, settings and files carry no id: the
 * host only ever relays the screen's own.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginTopic".
 */
export type PluginTopic =
  "snapshot" | "sessions" | "session-status" | "todos" | "artifacts" | "plugin" | "plugin-files";
/**
 * An operation of `/api/plugin/v1` a frame may call, named as the contract names it.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginOperation".
 */
export type PluginOperation =
  | (
      | "workspace.get"
      | "sessions.list"
      | "tickets.list"
      | "tickets.get"
      | "pins.list"
      | "pins.done"
      | "pins.undone"
      | "asks.list"
      | "todos.list"
      | "artifacts.list"
      | "storage.get"
      | "storage.set"
      | "storage.delete"
      | "storage.list"
      | "settings.get"
      | "sessions.transcript"
      | "github.graphql"
      | "files.read"
      | "ecluse.queues"
    )
  | "net.fetch";
/**
 * A frame the host posts to the screen.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginBridgeToFrame".
 */
export type PluginBridgeToFrame =
  | {
      kind: "init";
      v: number;
      host: PluginHostInfo;
      plugin: PluginContext;
      theme: PluginThemeTokens;
      /**
       * What this frame is drawn as: a dock tab, or a dashboard card (contract 1.5). Absent from a host before 1.5: a tab.
       */
      surface?: "tab" | "card";
      /**
       * The kinds of permission the user allowed the plugin, e.g. `sessions.read`.
       */
      grants: string[];
      /**
       * The same permissions with their exact scopes (owners, paths, origins).
       */
      permissions?: Permission[];
    }
  | {
      kind: "theme";
      v: number;
      theme: PluginThemeTokens;
    }
  | {
      kind: "changed";
      v: number;
      topics: PluginTopic[];
    }
  | {
      kind: "result";
      v: number;
      id: number;
      ok: boolean;
      value?: unknown;
      error?: PluginBridgeError | null;
    }
  | {
      kind: "session-event";
      v: number;
      session: string;
      event: PluginSessionEvent;
    };
/**
 * The colour scheme the app draws.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginScheme".
 */
export type PluginScheme = "light" | "dark";
/**
 * What a plugin may be allowed to do.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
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
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "TranscriptScope".
 */
export type TranscriptScope = "main" | "any";
/**
 * The GitHub owners whose account `github.read` may use: each named one, or every one.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "GithubOwners".
 */
export type GithubOwners = EveryOwner | string[];
/**
 * The one value `"any"` of `github.read`'s `owners`: every GitHub account Overlord has.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "EveryOwner".
 */
export type EveryOwner = "any";
/**
 * Why a host refused or failed a request.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginBridgeErrorCode".
 */
export type PluginBridgeErrorCode =
  | "permission_denied"
  | "invalid_params"
  | "not_found"
  | "unavailable"
  | "upstream"
  | "rate_limited"
  | "unsupported";
/**
 * What a failure's code alone does not say, when the host knows it (contract 1.3). Closed at its one kind: a new
 * variant would break every client of contract 1, so contract 1.11's GitHub details go in [`PluginGithubFailure`].
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginBridgeErrorReason".
 */
export type PluginBridgeErrorReason = {
  kind: "missing_scope";
  /**
   * The scopes the token holds, as GitHub's `X-OAuth-Scopes` lists them; empty when it sent none.
   */
  granted: string[];
};
/**
 * Why a GitHub read failed, beside the code (contract 1.11): what a screen needs to say what failed, why and what to do.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginGithubFailure".
 */
export type PluginGithubFailure =
  | {
      kind: "missing_scope";
      /**
       * The scopes the token holds, as GitHub's `X-OAuth-Scopes` lists them; empty when it sent none.
       */
      granted: string[];
      /**
       * The scopes GitHub's errors name as needed, each once; empty when its prose names none.
       */
      needed: string[];
      /**
       * Whose token it was.
       */
      token:
        | {
            kind: "app";
            name: string;
          }
        | {
            kind: "account";
            name?: string | null;
          }
        | {
            kind: "plugin";
          };
    }
  | {
      kind: "bad_credentials";
      /**
       * Whose token it was.
       */
      token:
        | {
            kind: "app";
            name: string;
          }
        | {
            kind: "account";
            name?: string | null;
          }
        | {
            kind: "plugin";
          };
    }
  | {
      kind: "no_token";
    }
  | {
      kind: "rate_limit";
      /**
       * When it resets, whole epoch seconds; none when GitHub did not say.
       */
      reset_ts?: number | null;
    }
  | {
      kind: "app_permissions";
      /**
       * The App's slug, as its settings URL names it.
       */
      app: string;
      /**
       * The organisation or user the App is installed on.
       */
      owner: string;
      /**
       * Each permission the installation lacks, as `name: level` (`issues: read`, `organization_projects: read`).
       */
      missing: string[];
    };
/**
 * What the host relays of a followed session, in a `session-event` frame.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginSessionEvent".
 */
export type PluginSessionEvent =
  | {
      type: "entry";
      entry: TranscriptEntryV1;
    }
  | {
      type: "live";
      live: boolean;
    }
  | {
      type: "reset";
      reason: string;
    };
/**
 * What a transcript entry is.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "TranscriptRoleV1".
 */
export type TranscriptRoleV1 =
  "user" | "assistant" | "thinking" | "tool" | "result" | "notice" | "ask" | "card" | "irc";
/**
 * What the screen is drawn as, which its page may answer with a compact layout (contract 1.5).
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginSurface".
 */
export type PluginSurface = "tab" | "card";
/**
 * Whose GitHub token a plugin's `github.graphql` call sent (contract 1.11).
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginGithubToken".
 */
export type PluginGithubToken =
  | {
      kind: "app";
      name: string;
    }
  | {
      kind: "account";
      name?: string | null;
    }
  | {
      kind: "plugin";
    };

/**
 * Both directions, for the one schema document the contract commits.
 */
export interface PluginBridge {
  to_host: PluginBridgeToHost;
  to_frame: PluginBridgeToFrame;
}
/**
 * The fields of a `KeyboardEvent` the app's shortcuts read.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginKey".
 */
export interface PluginKey {
  altKey: boolean;
  code: string;
  ctrlKey: boolean;
  key: string;
  metaKey: boolean;
  shiftKey: boolean;
}
/**
 * What the host says of itself.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginHostInfo".
 */
export interface PluginHostInfo {
  overlord_version: string;
  contract: ContractVersion;
}
/**
 * The contract this host serves.
 */
export interface ContractVersion {
  major: number;
  minor: number;
}
/**
 * What a screen is told of itself.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginContext".
 */
export interface PluginContext {
  /**
   * The plugin's id, as omp names it.
   */
  id: string;
  /**
   * The screen's id in the plugin's manifest.
   */
  screen: string;
  version: string;
  workspace: PluginWorkspace;
}
/**
 * The workspace a screen is shown in.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginWorkspace".
 */
export interface PluginWorkspace {
  name: string;
}
/**
 * The app's theme as a frame draws it: the scheme, every colour token's resolved value for it (the kit sets each as
 * `--<token>` on the frame's root), the fonts, and the interface text size (contract 1.8).
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginThemeTokens".
 */
export interface PluginThemeTokens {
  scheme: PluginScheme;
  colours: {
    [k: string]: string | undefined;
  };
  fonts: PluginFonts;
  /**
   * Settings → Reading's interface text size, a multiplier (1 is the default): the kit sets it as
   * `--ui-text-scale`, which every `--text-<step>` reads through `--type-scale`, as the app's own text does.
   */
  text_scale?: number | null;
}
/**
 * The two font stacks a frame draws with.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginFonts".
 */
export interface PluginFonts {
  sans: string;
  mono: string;
}
/**
 * A failed request: a code to branch on and words for the person.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "PluginBridgeError".
 */
export interface PluginBridgeError {
  code: PluginBridgeErrorCode;
  message: string;
  /**
   * Why, beyond the code, when the host knows it (contract 1.3).
   */
  reason?: PluginBridgeErrorReason | null;
  /**
   * Why a GitHub read failed, when it is one (contract 1.11).
   */
  github?: PluginGithubFailure | null;
}
/**
 * One entry of a session's conversation.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "TranscriptEntryV1".
 */
export interface TranscriptEntryV1 {
  /**
   * When its message was written (epoch ms); null when the agent recorded no time.
   */
  at?: number | null;
  role: TranscriptRoleV1;
  text: string;
  /**
   * The tool a `tool` entry calls or a `result` entry answers; null on other roles.
   */
  tool?: string | null;
  /**
   * A `result` whose tool failed; false on every other entry.
   */
  error: boolean;
  /**
   * Who sent an `irc` message: overlordd or a session's name; null on other roles.
   */
  from?: string | null;
}
/**
 * The contract version a plugin was written for.
 *
 * This interface was referenced by `PluginBridge`'s JSON-Schema
 * via the `definition` "ContractVersion".
 */
export interface ContractVersion1 {
  major: number;
  minor: number;
}
