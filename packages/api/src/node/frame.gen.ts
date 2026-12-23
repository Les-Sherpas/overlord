// Generated from contract/node/v1/frame.schema.json by scripts/gen-node-types.ts. Do not edit.
// Regenerate with `just node-schemas`.

/**
 * One frame of `overlord-node/1`, either direction; `node` is the node it comes from or goes to.
 */
export type Frame = {
  /**
   * The protocol's major: 1 in this contract.
   */
  v: number;
  id: FrameId;
  /**
   * The sender's frame counter: strictly increasing per node and direction, kept across reconnects, so a frame
   * replayed from the outbox keeps its `seq` and the receiver drops one it already took.
   */
  seq: number;
  node: NodeId;
} & (
  | {
      t: "hello";
      body: HelloBody;
    }
  | {
      t: "load";
      body: LoadBody;
    }
  | {
      t: "spawn";
      body: SpawnBody;
    }
  | {
      t: "send";
      body: SendBody;
    }
  | {
      t: "stop";
      body: StopBody;
    }
  | {
      t: "op";
      body: OpBody;
    }
  | {
      t: "ask_approval";
      body: AskApprovalBody;
    }
  | {
      t: "exec";
      body: ExecBody;
    }
  | {
      t: "exec_result";
      body: ExecResultBody;
    }
  | {
      t: "exec_mode";
      body: ExecModeBody;
    }
  | {
      t: "exec_mode_result";
      body: ExecModeResultBody;
    }
  | {
      t: "upgrade";
      body: UpgradeBody;
    }
  | {
      t: "vault";
      body: VaultBody;
    }
  | {
      t: "vault_result";
      body: VaultResultBody;
    }
  | {
      t: "host_exec";
      body: HostExecBody;
    }
  | {
      t: "host_exec_result";
      body: HostExecResultBody;
    }
  | {
      t: "approval";
      body: ApprovalBody;
    }
  | {
      t: "approve";
      body: ApproveBody;
    }
  | {
      t: "deny";
      body: DenyBody;
    }
  | {
      t: "event";
      body: EventBody;
    }
  | {
      t: "artifact";
      body: ArtifactBody;
    }
  | {
      t: "ask";
      body: Ask;
    }
  | {
      t: "session";
      body: SessionBody;
    }
  | {
      t: "tail";
      body: TailBody;
    }
  | {
      t: "peers";
      body: PeersBody;
    }
  | {
      t: "irc";
      body: IrcBody;
    }
  | {
      t: "irc_result";
      body: IrcResultBody;
    }
  | {
      t: "owner_review";
      body: OwnerReviewBody;
    }
  | {
      t: "ack";
      body: AckBody;
    }
  | {
      t: "error";
      body: ErrorBody;
    }
);
/**
 * A frame's own id (a ULID): what an `ack` or an `error` names.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "FrameId".
 */
export type FrameId = string;
/**
 * A node, as the central's registry names it (minted at enrollment).
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "NodeId".
 */
export type NodeId = string;
/**
 * A password manager a vault node opens windows of.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "Provider".
 */
export type Provider = "1password" | "bitwarden";
/**
 * How a window was opened: Touch ID, the password typed in the Mac's sheet, or the password typed in an SSH login.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "Via".
 */
export type Via = "biometric" | "password" | "ssh";
/**
 * Where a node's move to the central's release stands.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "NodeUpgradeState".
 */
export type NodeUpgradeState = "installing" | "restarting" | "failed";
/**
 * What a node does with the central's commands, as its own `overlordd.json` sets it (`nodes.exec`): the node decides,
 * never the central. Ordered from the strictest: a change up this order lets more run without asking the node's user.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ExecMode".
 */
export type ExecMode = "off" | "approve" | "unattended";
/**
 * What `send` delivers.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "SendMessage".
 */
export type SendMessage =
  | {
      kind: "notice";
      text: string;
    }
  | {
      kind: "prompt";
      text: string;
      behavior?: StreamingBehavior | null;
      images?: ImageContent[];
    }
  | {
      kind: "ask_reply";
      pid: number;
      request: string;
      reply: AskReply;
    }
  | {
      kind: "abort";
    };
/**
 * How a prompt joins a running turn (the agent's `streamingBehavior`): now (`steer`) or once it would stop
 * (`followUp`).
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "StreamingBehavior".
 */
export type StreamingBehavior = "steer" | "followUp";
/**
 * A host's answer to a form: a cancellation, or the submitted values by control name.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "AskReply".
 */
export type AskReply =
  | {
      cancelled: true;
    }
  | {
      data: {
        [k: string]: string | number | boolean | string[] | undefined;
      };
    };
/**
 * How `stop` ends a session.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "StopMode".
 */
export type StopMode = "quiet" | "kill";
/**
 * What `op` does.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "Op".
 */
export type Op =
  | {
      kind: "snapshot";
      generated?: GeneratedEntry[];
    }
  | {
      kind: "restore";
      artifact: Sha256;
    }
  | {
      kind: "fetch";
      refs: string[];
    }
  | {
      kind: "run";
      request: string;
      command: string;
    };
/**
 * What a generated path is; every kind stays behind alike, and is rebuilt on the target.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "GeneratedKind".
 */
export type GeneratedKind = "build_output" | "dependencies" | "cache";
/**
 * A SHA-256 digest: 64 lowercase hexadecimal digits.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "Sha256".
 */
export type Sha256 = string;
/**
 * What a `vault` asks.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "VaultCall".
 */
export type VaultCall =
  | {
      kind: "grant";
      provider: Provider;
      duration_s: number;
      reason: string;
      session: string;
      /**
       * @minItems 1
       * @maxItems 16
       */
      items?:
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
          ];
    }
  | {
      kind: "search";
      grant: string;
      query: string;
      session?: string | null;
    }
  | {
      kind: "resolve";
      grant: string;
      /**
       * @minItems 1
       * @maxItems 32
       */
      refs: [string, ...string[]];
      session?: string | null;
    }
  | {
      kind: "revoke";
      grant: string;
      session?: string | null;
    }
  | {
      kind: "unlock";
      provider: Provider;
      duration_s: number;
      /**
       * Why, shown to the user quoted as the central's words: 1 to 200 characters.
       */
      reason: string;
      /**
       * The session that asks, as the central authenticated it: shown to the user.
       */
      session: string;
    }
  | {
      kind: "lock";
      provider: Provider;
      /**
       * Who locks: a session, or `user` from the panel. Kept in the node's log only.
       */
      session: string;
    }
  | {
      kind: "create";
      provider: Provider;
      /**
       * The vault (1Password) the item goes in, by name or id.
       */
      vault: string;
      title: string;
      category: ItemCategory;
      /**
       * @minItems 1
       * @maxItems 8
       */
      fields:
        | [NewField]
        | [NewField, NewField]
        | [NewField, NewField, NewField]
        | [NewField, NewField, NewField, NewField]
        | [NewField, NewField, NewField, NewField, NewField]
        | [NewField, NewField, NewField, NewField, NewField, NewField]
        | [NewField, NewField, NewField, NewField, NewField, NewField, NewField]
        | [NewField, NewField, NewField, NewField, NewField, NewField, NewField, NewField];
      /**
       * Tags besides [`CREATED_TAG`] and the ticket, which the node adds itself.
       *
       * @maxItems 8
       */
      tags?:
        | []
        | [string]
        | [string, string]
        | [string, string, string]
        | [string, string, string, string]
        | [string, string, string, string, string]
        | [string, string, string, string, string, string]
        | [string, string, string, string, string, string, string]
        | [string, string, string, string, string, string, string, string];
      /**
       * The session that asks, as the central authenticated it: shown to the user.
       */
      session: string;
      /**
       * The open tickets the session holds: shown to the user, each tagged.
       */
      tickets?: string[];
    }
  | {
      kind: "find";
      provider: Provider;
      query: string;
      session: string;
    }
  | {
      kind: "read";
      /**
       * @minItems 1
       * @maxItems 32
       */
      refs: [string, ...string[]];
      session: string;
    };
/**
 * The kind of item a create makes: 1Password's categories that hold labelled fields.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ItemCategory".
 */
export type ItemCategory =
  "api_credential" | "password" | "login" | "secure_note" | "server" | "database";
/**
 * The type of a created field.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "FieldKind".
 */
export type FieldKind = ("url" | "email") | "concealed" | "text";
/**
 * What a `vault_result` says.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "VaultAnswer".
 */
export type VaultAnswer =
  | {
      kind: "granted";
      grant: GrantInfo;
      reused: boolean;
    }
  | {
      kind: "found";
      items: FoundItem[];
    }
  | {
      kind: "created";
      item: FoundItem;
    }
  | {
      kind: "resolved";
      values: ResolvedRef[];
    }
  | {
      kind: "revoked";
      grant: string;
    }
  | {
      kind: "closed";
      grant: string;
      why: ClosedWhy;
    }
  | {
      kind: "refused";
      code: VaultRefusal;
      detail: string;
    }
  | {
      kind: "unlocked";
      window: WindowInfo;
      reused?: boolean;
    }
  | {
      kind: "locked";
      provider: Provider;
    }
  | {
      kind: "window_closed";
      provider: Provider;
      why: ClosedWhy;
    };
/**
 * Why a window closed by itself.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ClosedWhy".
 */
export type ClosedWhy = "expired" | "failed" | "stopped" | "exhausted";
/**
 * Why the node refused a `vault`. Closed: a central refuses a code it does not know.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "VaultRefusal".
 */
export type VaultRefusal =
  | "denied"
  | "cancelled"
  | "timed_out"
  | "unavailable"
  | "sign_in_failed"
  | "no_grant"
  | "bad_ref"
  | "out_of_scope"
  | "exhausted"
  | "busy"
  | "invalid"
  | "blacklisted"
  | "no_window"
  | "rekey"
  | "exists";
/**
 * What a `host_exec` asks.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "HostExecCall".
 */
export type HostExecCall =
  | {
      kind: "run";
      /**
       * The program and its arguments, as they are.
       *
       * @minItems 1
       * @maxItems 256
       */
      argv: [string, ...string[]];
      /**
       * An absolute directory on the Mac; none: the user's home.
       */
      cwd?: string | null;
      timeout_s: number;
      /**
       * The central's `nodes.host-exec`: never `off` (the central refuses those itself).
       */
      mode: "off" | "ask" | "grant-30m" | "never-ask";
      /**
       * Who asks, as the central authenticated it (`session:<name>`, `user`): shown in the Mac's prompt.
       */
      who: string;
    }
  | {
      kind: "lock";
      who: string;
    };
/**
 * How the Mac confirms a command, ordered from the strictest: `off` runs none, `ask` asks Touch ID for each,
 * `grant-30m` asks once for a 30-minute window, `never-ask` asks for none.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "HostExecMode".
 */
export type HostExecMode = "off" | "ask" | "grant-30m" | "never-ask";
/**
 * What a `host_exec_result` says.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "HostExecAnswer".
 */
export type HostExecAnswer =
  | {
      kind: "ran";
      /**
       * The mode the Mac applied: the stricter of the call's and the Mac's floor.
       */
      mode: "off" | "ask" | "grant-30m" | "never-ask";
      /**
       * When the `grant-30m` window it ran under closes (epoch seconds); none under another mode.
       */
      window_until_ts?: number | null;
      /**
       * Its exit code; 124 when it was stopped at its timeout.
       */
      exit_code: number;
      /**
       * True when the Mac stopped it at its `timeout_s`.
       */
      timed_out: boolean;
      /**
       * The first [`HOST_EXEC_OUTPUT_MAX_BYTES`] of its stdout, as lossy UTF-8.
       */
      stdout: string;
      stdout_truncated: boolean;
      stderr: string;
      stderr_truncated: boolean;
      duration_ms: number;
    }
  | {
      kind: "locked";
    }
  | {
      kind: "refused";
      code: HostExecRefusal;
      /**
       * The mode the Mac applied, when it got that far.
       */
      mode?: HostExecMode | null;
      /**
       * For a person.
       */
      detail: string;
    };
/**
 * Why a command did not run.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "HostExecRefusal".
 */
export type HostExecRefusal = "denied" | "timed_out" | "off" | "unavailable" | "invalid";
/**
 * What `event` reports.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "SessionEvent".
 */
export type SessionEvent =
  | {
      kind: "status";
      status: SessionStatus;
    }
  | {
      kind: "agent";
      pid: number;
      event: {
        [k: string]: unknown | undefined;
      };
    }
  | {
      kind: "ask_withdrawn";
      pid: number;
      request: string;
    }
  | {
      kind: "transcript";
      file: string;
      offset: number;
      data: string;
    };
/**
 * One step of a transcript transfer. Each file travels as the manifest that names its digest and size, then one
 * [`SessionOp::Piece`] per chunk, so no message ever carries a whole transcript. `dir` is the bucket omp keeps a
 * session in (`-srv-app-a1b2c3`, one path component), so the transcript lands in the destination's own sessions root
 * under the same name and neither side ever names a path on the other machine.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "SessionOp".
 */
export type SessionOp =
  | {
      kind: "read";
      file: string;
    }
  | {
      kind: "manifest";
      dir: string;
      files: SessionFile[];
    }
  | {
      kind: "put";
      dir: string;
      files: SessionFile[];
    }
  | {
      kind: "piece";
      path: string;
      sha256: Sha256;
      total_bytes: number;
      offset: number;
      data: string;
    }
  | {
      kind: "done";
      have: boolean;
      file?: string | null;
      digest?: string | null;
      detail?: string | null;
    }
  | {
      kind: "abort";
      why: string;
    };
/**
 * Internal owner review traffic, distinct from agent event streaming.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "OwnerReviewBody".
 */
export type OwnerReviewBody =
  | {
      kind: "start";
      owner: string;
      run_id: string;
      request: OwnerReviewRequest;
      /**
       * UTC epoch milliseconds: the node must not dispatch the native review at or after this time.
       */
      expires_at_ms: number;
    }
  | {
      kind: "started";
      owner: string;
      run_id: string;
    }
  | {
      kind: "refused";
      owner: string;
      run_id: string;
      detail: string;
    }
  | {
      kind: "completed";
      owner: string;
      receipt: OwnerReviewReceipt;
    };
/**
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "OwnerReviewMethod".
 */
export type OwnerReviewMethod = "omp-review" | "ocr-delegate";
/**
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "OwnerReviewVerdict".
 */
export type OwnerReviewVerdict = "clean" | "findings";
/**
 * Why a frame was refused. Closed: a receiver refuses a code it does not know. A code is added only where its
 * receiver is sure to know it (decision D18): `op_failed` answers an `op`, which only a central that knows it sends;
 * `prompt_cancelled` answers an `op` `run`, which no released central sends without knowing it.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ErrorCode".
 */
export type ErrorCode =
  | "version_unsupported"
  | "node_unavailable"
  | "approval_mismatch"
  | "stale_epoch"
  | "unknown_type"
  | "unauthenticated"
  | "replay"
  | "malformed"
  | "op_failed"
  | "prompt_cancelled";

/**
 * `hello`: who the node is and what it can do.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "HelloBody".
 */
export interface HelloBody {
  /**
   * The majors the node speaks; the central refuses it with `version_unsupported` when it speaks none of them.
   */
  majors: number[];
  caps: NodeCaps;
  host: HostFacts;
  /**
   * The Overlord release the node runs (`X.Y.Z`); absent from a node older than the self-upgrade.
   */
  version?: string | null;
}
/**
 * Feature levels of the node's overlordd.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "NodeCaps".
 */
export interface NodeCaps {
  /**
   * The node feature's level: 1.
   */
  nodes: number;
  /**
   * The session layer's level: 1 when the node binds `OVERLORD_URL` to the central's URL for each session it
   * spawns (the central's `spawn` then carries the session's token: docs/design/distributed-overlord README §8);
   * 0, or absent, from a node older than it, which the central sends no session.
   */
  session_layer?: number;
  /**
   * The approval asks' level: 1 when the node takes `ask_approval` frames (its sessions ask for a machine change
   * through the central); 0, or absent, from a node older than it, which the central sends none.
   */
  ask_approval?: number;
  /**
   * The direct command level: 1 when the node takes `exec` frames (the central runs one command on it and reads
   * back its exit code and output); 0, or absent, from a node older than it, which the central sends none.
   */
  exec?: number;
  /**
   * The session move's level: 2 when the node takes the `session` frame, so a session's transcript may be read from
   * and written to it (docs/design/distributed-overlord README section 7, plan T9); 0, or absent, from a node older
   * than the frame, which would refuse it `malformed`, and no session is ever moved to or off it. Level 1 named no
   * file in its `read`, so a central would ask a stopped session where its transcript is and the move would fail
   * half way: a pair below 2 is refused before anything stops.
   */
  session_move?: number;
  /**
   * The transcript tail's level: 1 when the node takes `tail` frames and answers them with `transcript` events;
   * 0, or absent, from a node older than it, which the central sends none and whose sessions it reads no
   * transcript of.
   */
  transcript_tail?: number;
  /**
   * The self-upgrade's level: 1 when the node takes `upgrade` frames (it installs the central's release and
   * restarts into it) and reports how that goes in its `load`'s `upgrade`; 0, or absent, from a node older than it,
   * which the central sends none.
   */
  self_upgrade?: number;
  /**
   * The mesh bridge's level: 1 when the node takes `peers`, `irc` and `irc_result` frames (its sessions and the
   * central's message each other over omp's IRC, `agent://<pid>`, each host's overlordd joining its own omp mesh as
   * the sessions that run elsewhere) and its `load` names its sessions on its mesh (`peers`); 0, or absent, from a
   * node older than it, which the central sends none and whose sessions it reaches by no message.
   */
  mesh_bridge?: number;
  /**
   * The exec mode's level: 1 when the node takes `exec_mode` frames and its `load` names its `exec_mode`; 0, or
   * absent, from a node older than it, which the central sends none.
   */
  exec_mode?: number;
}
/**
 * The node's machine, as placement reads it.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "HostFacts".
 */
export interface HostFacts {
  /**
   * Rust's `std::env::consts::OS`: `linux`.
   */
  os: string;
  /**
   * Rust's `std::env::consts::ARCH`: `aarch64`, `x86_64`.
   */
  arch: string;
  cpus: number;
  memory_total_bytes: number;
  disk_free_bytes: number;
  /**
   * The tools found on the node (`brew`, `xcodebuild`): the capabilities placement matches a task's needs against.
   */
  tools: string[];
}
/**
 * `load`: the node's heartbeat.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "LoadBody".
 */
export interface LoadBody {
  /**
   * The sessions whose child runs now, by name.
   */
  sessions: string[];
  /**
   * The one-minute load average.
   */
  load_average: number;
  memory_free_bytes: number;
  disk_free_bytes: number;
  /**
   * Spawns waiting to start.
   */
  queue_len: number;
  /**
   * What the node can do beyond running sessions, as of its last probe: `vault:1password`, `vault:bitwarden`, and
   * on a vault node `vault-unlock` and `authenticate:biometric` or `authenticate:ssh`.
   * Absent from a node older than it.
   */
  capabilities?: string[];
  /**
   * Obsolete since the vault cutover: no node holds a grant any more, so this is always empty. Kept so that
   * overlord-node/1 still accepts a `load` from a node that sends it.
   */
  grants?: GrantInfo[];
  /**
   * The unlock windows open on the node (a vault node), no secret in them: a central that restarted learns them
   * again here. Absent from a node older than windows.
   */
  windows?: WindowInfo[];
  /**
   * Where the node's move to the central's release stands; absent when none is under way and the last did not
   * fail, and from a node older than the self-upgrade.
   */
  upgrade?: NodeUpgrade | null;
  /**
   * The sessions on the node's omp mesh, as they publish themselves there: the central joins its own mesh as each
   * of them, so its sessions message them. Absent from a node older than the mesh bridge.
   */
  peers?: MeshPeer[];
  /**
   * The node's own `nodes.exec` as it reads it now: `off` also when it cannot read it. Absent from a node older
   * than the exec mode.
   */
  exec_mode?: ExecMode | null;
}
/**
 * An obsolete grant, as a node before the vault cutover reported it: no secret in it.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "GrantInfo".
 */
export interface GrantInfo {
  grant: string;
  provider: Provider;
  session: string;
  items?: string[];
  reason: string;
  opened_ts: number;
  until_ts: number;
}
/**
 * An open unlock window, as the node reports it in `load`, `unlocked` and `window_closed`: one per provider per
 * vault node, workspace-wide (any allowed session reads through it), no secret in it.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "WindowInfo".
 */
export interface WindowInfo {
  provider: Provider;
  via: Via;
  /**
   * The session whose `unlock_vault` opened it; none when it opened from an SSH login.
   */
  opened_by?: string | null;
  /**
   * Why, as the central said it; none when it opened from an SSH login.
   */
  reason?: string | null;
  /**
   * When it opened (epoch seconds).
   */
  opened_ts: number;
  /**
   * When it closes (epoch seconds).
   */
  until_ts: number;
}
/**
 * A node's move to the central's release, as its `load` reports it.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "NodeUpgrade".
 */
export interface NodeUpgrade {
  state: NodeUpgradeState;
  /**
   * The release it moves to.
   */
  version: string;
  /**
   * Why it failed, for a person; absent while it goes on.
   */
  detail?: string | null;
  /**
   * When this state began (epoch seconds): a new failure of the same release has a new `at`.
   */
  at: number;
}
/**
 * A session on one host's omp mesh, as another host's overlordd publishes it on its own: the name it goes by (its
 * session's), where it runs and its state.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "MeshPeer".
 */
export interface MeshPeer {
  /**
   * The session's name: the title its omp publishes, unique across every host.
   */
  name: string;
  /**
   * Its working directory on its own host.
   */
  cwd: string;
  /**
   * The state its omp publishes (`idle`, `running`, …), as omp spells it.
   */
  status: string;
}
/**
 * `spawn`: start an omp session in one of the node's replicas. `spec` is the session host's own spec, unchanged:
 * its `restore` names the session file to reopen, none starts a new one.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "SpawnBody".
 */
export interface SpawnBody {
  /**
   * The replica, as a path relative to the node's home (`worktrees/<slug>`, `folders/<name>`).
   */
  replica: string;
  /**
   * The ticket that owns the session, by slug.
   */
  ticket?: string | null;
  spec: SpawnSpec;
}
/**
 * What `RpcHost.start` asks the session host to run.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "SpawnSpec".
 */
export interface SpawnSpec {
  session: string;
  /**
   * From `open_home`; `None` when the caller has no record of it (`overlord session set-model` runs in another
   * process): the session host's own copy of the home wins.
   */
  cwd?: string | null;
  env: {
    [k: string]: string | undefined;
  };
  label?: string | null;
  model?: string | null;
  /**
   * Configured thinking selector, separate from the model. When absent, the model may be a legacy selector.
   */
  thinking?: string | null;
  /**
   * The model is a verified catalog ID, not a legacy selector.
   */
  model_exact?: boolean;
  restore?: string | null;
  /**
   * The one file appended to the system prompt: the common prompt, then the session's profile (the agent keeps only
   * the last `--append-system-prompt`).
   */
  appendSystemPrompt: string[];
  /**
   * Extra omp config overlays, each a `--config` after omp's own (an A/B arm's skill filter). Absent in a store
   * older than the field.
   */
  config?: string[];
  /**
   * Plugin folders omp loads for this session, each a `--plugin-dir` (the dev folders of `plugins.dev_dirs`). Absent
   * in a store older than the field.
   */
  plugin_dirs?: string[];
  /**
   * Set on a spin-off: the child forks another session's transcript instead of resuming one, and the host keeps
   * it out of its store, never hibernates it and never restarts it.
   */
  fork?: Fork | null;
}
/**
 * What a spin-off forks, and where its own session file lives.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "Fork".
 */
export interface Fork {
  /**
   * The session file the fork copies; read only.
   */
  source: string;
  /**
   * The directory the fork's own session file is written in (`--session-dir`).
   */
  sessionDir: string;
}
/**
 * `send`: something for a session's agent.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "SendBody".
 */
export interface SendBody {
  session: string;
  message: SendMessage;
}
/**
 * The agent's `ImageContent`: a picture a prompt carries, base64 in `data`.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ImageContent".
 */
export interface ImageContent {
  type: "image";
  data: string;
  mimeType: "image/png" | "image/jpeg" | "image/gif" | "image/webp";
}
/**
 * `stop`: end a session.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "StopBody".
 */
export interface StopBody {
  session: string;
  mode: StopMode;
  /**
   * How long a `quiet` stop waits for the turn to end before it kills the child.
   */
  deadline_secs: number;
}
/**
 * `op`: a file or process operation on a replica the node holds the lease of.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "OpBody".
 */
export interface OpBody {
  /**
   * The replica, relative to the node's home.
   */
  replica: string;
  /**
   * The lease epoch the central holds for this node; a stale one is refused with `stale_epoch`.
   */
  epoch: number;
  op: Op;
}
/**
 * One entry of `nodes.replica.generated`: a path matching `glob` that git ignores is generated, and stays behind.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "GeneratedEntry".
 */
export interface GeneratedEntry {
  /**
   * gitignore-like: `*` and `?` match within one name; a trailing `/` matches a directory only; a glob with no
   * other `/` matches a name at any depth, one with an inner `/` the path from the replica's root.
   */
  glob: string;
  kind: GeneratedKind;
}
/**
 * `ask_approval`: what a node's session asked the central for, in its own words: the node checks the session is one
 * it hosts, mints the request and sends its `approval`; what it refuses, and later the user's answer and the run's
 * result, reach the session as notices.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "AskApprovalBody".
 */
export interface AskApprovalBody {
  session: string;
  /**
   * The exact command line.
   */
  command: string;
  /**
   * The digest of the script the command fetches and runs, when it does.
   */
  script_sha256?: Sha256 | null;
  /**
   * Why, for the user.
   */
  why: string;
}
/**
 * `exec`: one command the central runs on the node directly, with no session: the node daemon's user runs it, in
 * a process group of its own, with no terminal and no password prompt, and answers `exec_result` naming `request`.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ExecBody".
 */
export interface ExecBody {
  /**
   * The central's id for this run, unique per run: the `exec_result` names it.
   */
  request: string;
  /**
   * The program and its arguments, run as they are (no shell); a shell command travels as `["/bin/sh", "-c",
   * <command>]`.
   *
   * @minItems 1
   */
  argv: [string, ...string[]];
  /**
   * An absolute directory on the node to run in; none: the node daemon's user's home.
   */
  cwd?: string | null;
  /**
   * The node stops the command's process group past this many seconds.
   */
  timeout_s: number;
  /**
   * Text for the command's stdin; none: stdin is empty.
   */
  stdin?: string | null;
}
/**
 * `exec_result`: how an `exec` ended.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ExecResultBody".
 */
export interface ExecResultBody {
  /**
   * The `exec`'s `request`.
   */
  request: string;
  /**
   * The command's exit code; none when it never started, or a signal ended it.
   */
  exit_code?: number | null;
  /**
   * The signal that ended it, when one did (the node's stop at its timeout among them).
   */
  signal?: number | null;
  /**
   * True when the node stopped it at its `timeout_s`.
   */
  timed_out: boolean;
  /**
   * The first [`EXEC_OUTPUT_MAX_BYTES`] of its stdout, as lossy UTF-8.
   */
  stdout: string;
  /**
   * True when stdout had more than it carries.
   */
  stdout_truncated: boolean;
  /**
   * The first [`EXEC_OUTPUT_MAX_BYTES`] of its stderr, as lossy UTF-8.
   */
  stderr: string;
  stderr_truncated: boolean;
  /**
   * From its start to its end, in milliseconds.
   */
  duration_ms: number;
  /**
   * Why the node did not run it, when it did not (a `cwd` that is no directory, a program not found, a node daemon
   * running as root): for a person; `exit_code` and `signal` are then none.
   */
  not_run?: string | null;
}
/**
 * `exec_mode`: the central asks the node to set its own `nodes.exec` to `mode`, and the node answers
 * `exec_mode_result` naming `request`.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ExecModeBody".
 */
export interface ExecModeBody {
  /**
   * The central's id for this change, unique per change: the `exec_mode_result` names it.
   */
  request: string;
  mode: ExecMode;
}
/**
 * `exec_mode_result`: the node's `nodes.exec` once it handled an `exec_mode`.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ExecModeResultBody".
 */
export interface ExecModeResultBody {
  /**
   * The `exec_mode`'s `request`.
   */
  request: string;
  /**
   * What a node does with the central's commands, as its own `overlordd.json` sets it (`nodes.exec`): the node decides,
   * never the central. Ordered from the strictest: a change up this order lets more run without asking the node's user.
   */
  mode: "off" | "approve" | "unattended";
  /**
   * Why the node did not set the mode asked for (its user denied it on the node, it cannot ask them, its file cannot
   * be written): for a person; none once set.
   */
  not_set?: string | null;
}
/**
 * `upgrade`: the central's release, which the node must run. The central sends it after a `hello` whose `version`
 * differs, only to a node whose `hello` names `caps.self_upgrade`; older or newer, the node moves to it.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "UpgradeBody".
 */
export interface UpgradeBody {
  /**
   * `X.Y.Z`.
   */
  version: string;
}
/**
 * `vault`: the central asks the node something of its vault.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "VaultBody".
 */
export interface VaultBody {
  /**
   * The central's id for this call; the `vault_result` names it.
   */
  request: string;
  call: VaultCall;
}
/**
 * One field of an item to create: its label, its type, and its value, or none for the user to paste on the node.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "NewField".
 */
export interface NewField {
  label: string;
  type: FieldKind;
  /**
   * The value, held by the central from a capture; none: the node asks the user to paste it.
   */
  value?: string | null;
}
/**
 * `vault_result`: the node's answer to a `vault`, or a window opening or closing by itself (`request` none).
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "VaultResultBody".
 */
export interface VaultResultBody {
  request?: string | null;
  answer: VaultAnswer;
}
/**
 * One item `find` found.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "FoundItem".
 */
export interface FoundItem {
  provider: Provider;
  /**
   * The vault (1Password) or folder (Bitwarden) it is in, when it has one.
   */
  vault?: string | null;
  item: string;
  id: string;
  fields: FoundField[];
}
/**
 * One field of a found item: its label, type and ref; never its value.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "FoundField".
 */
export interface FoundField {
  label: string;
  /**
   * The vault's own field type (`concealed`, `string`, `password`…).
   */
  type: string;
  ref: string;
}
/**
 * One resolved ref.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ResolvedRef".
 */
export interface ResolvedRef {
  ref: string;
  /**
   * The value as text: exact when its bytes are UTF-8; else each invalid sequence replaced by U+FFFD, which only a
   * central predating `value_base64` reads.
   */
  value: string;
  /**
   * The value's exact bytes in standard padded base64, sent only when they are not UTF-8 (a binary file attachment,
   * a DER certificate): the central takes these over `value`.
   */
  value_base64?: string | null;
}
/**
 * `host_exec`: the central asks the vault node something of its Mac's commands.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "HostExecBody".
 */
export interface HostExecBody {
  /**
   * The central's id for this call; the `host_exec_result` names it.
   */
  request: string;
  call: HostExecCall;
}
/**
 * `host_exec_result`: the node's answer to a `host_exec`.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "HostExecResultBody".
 */
export interface HostExecResultBody {
  request: string;
  answer: HostExecAnswer;
}
/**
 * `approval`: a machine change a node's session wants to make, shown to the user before anything runs.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ApprovalBody".
 */
export interface ApprovalBody {
  /**
   * The node's id for the request, named by `approve`, `deny` and `op` `run`.
   */
  request: string;
  session: string;
  /**
   * The exact command line.
   */
  command: string;
  /**
   * The digest of the script the command fetches and runs, when it does.
   */
  script_sha256?: Sha256 | null;
  /**
   * Why, for the user.
   */
  why: string;
}
/**
 * `approve`: the user approved the request, bound to the exact command's digest.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ApproveBody".
 */
export interface ApproveBody {
  request: string;
  command_sha256: Sha256;
}
/**
 * `deny`: the user refused the request; its command never runs.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "DenyBody".
 */
export interface DenyBody {
  request: string;
}
/**
 * `event`: what happened in a session on the node.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "EventBody".
 */
export interface EventBody {
  session: string;
  /**
   * The session's event counter: in order, from 1; the central drops a `(node, session, seq)` it already took.
   */
  seq: number;
  event: SessionEvent;
}
/**
 * What the supervisor knows about one session's child.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "SessionStatus".
 */
export interface SessionStatus {
  running: boolean;
  ready: boolean;
  session?: string | null;
  settled?: boolean | null;
  pid?: number | null;
  argv: string[];
  /**
   * The child holds a form (`ask`) nobody answered yet: its status word reads `blocked` then.
   */
  asking: boolean;
  /**
   * Where its agent runs (`home`, or the spec's `cwd`); `None` before either named one, and from a session host
   * older than the field.
   */
  cwd?: string | null;
  /**
   * How much of the model's context window the session fills, as the agent's `get_state` last said; `None` when it
   * cannot say (a fresh session, a model without a known window) and from a session host older than the field.
   */
  context?: ContextUsage | null;
  /**
   * The agent is compacting the session now (`get_state`'s `isCompacting`).
   */
  compacting?: boolean;
  /**
   * The child's `ready` frame said `supportsComposerPredictions`: it takes the composer-prediction commands. Stock
   * omp does not, and a session host older than the field never says it.
   */
  composer_predictions?: boolean;
  /**
   * Why the session host stopped restarting its agent: repeated early exits or an unavailable saved model choice.
   * `None` while it runs or may still restart, and from a session host older than the field. A start clears it.
   */
  failed?: string | null;
}
/**
 * `get_state`'s `contextUsage`: what the session holds against the model's window.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ContextUsage".
 */
export interface ContextUsage {
  /**
   * Tokens in context now; `None` right after a compaction, until the next turn measures it.
   */
  tokens?: number | null;
  contextWindow: number;
  /**
   * 0 to 100 and beyond when over the window.
   */
  percent: number;
}
/**
 * `artifact`: a piece of a bundle or file the central asked for; `sha256` is the digest of the whole artifact.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ArtifactBody".
 */
export interface ArtifactBody {
  sha256: Sha256;
  total_bytes: number;
  /**
   * Where this piece starts in the artifact.
   */
  offset: number;
  /**
   * The piece, base64.
   */
  data: string;
}
/**
 * A form (`ask`) a child raised: `request` is the agent's id for it, `html` the form.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "Ask".
 */
export interface Ask {
  session: string;
  pid: number;
  request: string;
  html: string;
}
/**
 * `session`: one session's transcript — the session file omp writes and the directory beside it, where its subagent
 * and advisor transcripts live — moved between holders (docs/design/distributed-overlord README section 7, decision
 * D8, plan T9). Both directions, and chunked: a transcript runs to tens of megabytes, past the uplink's message cap,
 * so no frame carries a whole one. A read is `read`, then the holder's `manifest`, a `piece` per chunk, then `done`;
 * a write is `put`, then the caller's pieces, then `done`. Only a holder whose `hello` says
 * [`NodeCaps::session_move`] is sent one: an older one would refuse it `malformed`.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "SessionBody".
 */
export interface SessionBody {
  /**
   * The session whose transcript this is, as both sides name it; one transfer per session at a time.
   */
  session: string;
  op: SessionOp;
}
/**
 * One file of a session's transcript, as a manifest names it.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "SessionFile".
 */
export interface SessionFile {
  /**
   * Its path, relative to the transfer's `dir` — the session file's own name
   * (`2026-12-13T06-15-12-238Z_01a26e0a-826e-734d-8f26-a73c6e524f5a.jsonl`) and, under it, the directory omp
   * keeps beside it (`2026-12-13T06-15-12-238Z_01a26e0a-826e-734d-8f26-a73c6e524f5a/local/2.log`), which holds
   * its subagent transcripts. Relative, so the same transcript lands under the destination's own sessions root:
   * the caller never names a path on a machine that is not its own.
   */
  path: string;
  size: number;
  sha256: Sha256;
}
/**
 * `tail`: send the session file `file` of `session` from byte `from` on, then what it grows by. `file` is the path the
 * node's own `status` named, which the node refuses outside its sessions root; `from` is the length of the central's
 * copy. A later `tail` of the session replaces the earlier one.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "TailBody".
 */
export interface TailBody {
  session: string;
  file: string;
  from: number;
}
/**
 * `peers`: every session the node's sessions may message that runs elsewhere (on the central or another node). The
 * node joins its omp mesh as each of them and leaves for one the list no longer names. Sent on each connection and
 * whenever the list changes, only to a node whose `hello` names `caps.mesh_bridge`.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "PeersBody".
 */
export interface PeersBody {
  peers: MeshPeer[];
}
/**
 * `irc`: one IRC message from a session to a session on another host, as omp's agent mesh carries it (`write
 * agent://<pid>`): the receiving host's overlordd delivers it on its own mesh from its peer named `from`, and answers
 * `irc_result` naming `request` with the mesh's receipt.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "IrcBody".
 */
export interface IrcBody {
  /**
   * The sender's id for this message, unique per message: the `irc_result` names it.
   */
  request: string;
  /**
   * The sending session's name.
   */
  from: string;
  /**
   * The sending agent within its session, as omp names it (`Main`, or a subagent's id).
   */
  from_agent: string;
  /**
   * The receiving session's name.
   */
  to: string;
  /**
   * The receiving agent within its session, as omp names it (`Main`, or a subagent's id).
   */
  to_agent: string;
  body: string;
  /**
   * omp's progress note (`agent://<id>?progress`): the receiver's per-peer budget does not count it.
   */
  progress?: boolean;
}
/**
 * `irc_result`: the receiving mesh's receipt for an `irc`, by its `request`.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "IrcResultBody".
 */
export interface IrcResultBody {
  request: string;
  /**
   * omp's receipt outcome: `injected`, `woken` or `revived` once the agent has the message; `failed` otherwise.
   */
  outcome: string;
  /**
   * Why it was not delivered, for the sender.
   */
  error?: string | null;
}
/**
 * The exact target and ownership epoch admitted by the central host.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "OwnerReviewRequest".
 */
export interface OwnerReviewRequest {
  workspace: string;
  repository: string;
  pull_request: number;
  method: OwnerReviewMethod;
  slot_no: number;
  head: string;
  merge_base: string;
  incarnation: number;
  epoch: number;
}
/**
 * A completed review reported by the managed OMP review runtime, not by an agent message or tool result.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "OwnerReviewReceipt".
 */
export interface OwnerReviewReceipt {
  version: number;
  runId: string;
  /**
   * OMP's conversation ID, independent of the Overlord session name and the transcript path.
   */
  sessionId: string;
  method: OwnerReviewMethod;
  repository: string;
  pullRequest: number;
  head: string;
  mergeBase: string;
  startedAt: string;
  completedAt: string;
  verdict: OwnerReviewVerdict;
  openFindings: number;
  summary: string;
}
/**
 * `ack`: every frame of the peer up to `through` (its `seq`) is taken; the sender may drop them from its outbox.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "AckBody".
 */
export interface AckBody {
  through: number;
}
/**
 * `error`: a frame was refused.
 *
 * This interface was referenced by `Frame`'s JSON-Schema
 * via the `definition` "ErrorBody".
 */
export interface ErrorBody {
  code: ErrorCode;
  /**
   * The refused frame, when its id could be read.
   */
  of?: FrameId | null;
  /**
   * The majors the refusing side speaks, with `version_unsupported`.
   */
  majors?: number[];
  /**
   * For a person; no program reads it.
   */
  detail: string;
}
