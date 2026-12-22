import { z } from "zod";
import { zSessionEvent } from "./client/zod.gen";

/**
 * The three frames of `GET /api/sessions/{id}/events`, from the generated `SessionEvent` schema. overlordd declares an agent
 * frame's data loose (any agent event), so the agent events the chat folds are parsed here, at the boundary, with the
 * shapes the agent writes under `messageUpdates: "delta"`; any
 * other agent event becomes `null`, which the chat ignores.
 */
const [workspaceFrame, entryFrame, agentFrame] = zSessionEvent.options;

/** A content block of an agent message; `arguments` is JSON text while a tool call streams. */
const zBlock = z.looseObject({
  type: z.string(),
  text: z.string().optional(),
  thinking: z.string().optional(),
  id: z.string().optional(),
  name: z.string().optional(),
  arguments: z.union([z.string(), z.record(z.string(), z.unknown())]).optional(),
  data: z.string().optional(),
  mimeType: z.string().optional(),
});
export type AgentBlock = z.infer<typeof zBlock>;

const zContent = z.union([z.string(), z.array(zBlock)]);

/** An agent message: a delta `message_update` carries only its role. */
export const zMessage = z.looseObject({
  role: z.string(),
  timestamp: z.number().optional(),
  content: zContent.optional(),
  toolCallId: z.string().optional(),
  toolName: z.string().optional(),
  isError: z.boolean().optional(),
  stopReason: z.string().optional(),
  errorMessage: z.string().optional(),
  /** An injected (`custom`) message's kind, whether the agent shows it, and what it carries besides its text. */
  customType: z.string().optional(),
  display: z.boolean().optional(),
  details: z.unknown().optional(),
  /** A user's message the agent took in while its turn ran. */
  steering: z.boolean().optional(),
});
export type AgentMessage = z.infer<typeof zMessage>;

const zDelta = z.looseObject({
  type: z.string(),
  contentIndex: z.number().optional(),
  delta: z.string().optional(),
  block: zBlock.optional(),
  content: z.union([z.string(), zBlock]).optional(),
  toolCall: zBlock.optional(),
  message: zMessage.optional(),
  error: zMessage.optional(),
});
export type AgentDelta = z.infer<typeof zDelta>;

/** What a backgrounded job reports of itself on its call's result and its later updates (`details.async`). */
const zDetails = z
  .looseObject({ async: z.looseObject({ state: z.string() }).optional() })
  .optional()
  .catch(undefined);

const zToolResult = z.looseObject({ content: zContent.optional(), details: zDetails });

const tool = { toolCallId: z.string(), toolName: z.string() };

/** A compaction's result, as its live end event carries it: the summary and tokens before, no `tokensAfter` (that is
 * only on the persisted line). Loose: omp keeps adding keys (`details`, `preserveData`) beside these. */
const zCompactionResult = z.looseObject({
  firstKeptEntryId: z.string().optional(),
  shortSummary: z.string().optional(),
  summary: z.string().optional(),
  tokensBefore: z.number().optional(),
});

const zAgentEvent = z.discriminatedUnion("type", [
  z.looseObject({ type: z.literal("agent_start") }),
  z.looseObject({ type: z.literal("agent_end") }),
  z.looseObject({ type: z.literal("model_changed") }),
  z.looseObject({
    type: z.literal("queue_update"),
    steering: z.array(z.string()),
    followUp: z.array(z.string()),
  }),
  /** omp's next-message offer, most likely first; `null` when it was retired (a turn began, the session changed). */
  z.looseObject({
    type: z.literal("composer_prediction"),
    choices: z.array(z.string()).nullable(),
  }),
  z.looseObject({ type: z.literal("message_start"), messageId: z.string(), message: zMessage }),
  z.looseObject({
    type: z.literal("message_update"),
    messageId: z.string(),
    assistantMessageEvent: zDelta,
  }),
  z.looseObject({ type: z.literal("message_end"), messageId: z.string(), message: zMessage }),
  z.looseObject({ type: z.literal("tool_execution_start"), ...tool, args: z.unknown() }),
  z.looseObject({
    type: z.literal("tool_execution_update"),
    ...tool,
    args: z.unknown(),
    partialResult: zToolResult.optional(),
  }),
  z.looseObject({
    type: z.literal("tool_execution_end"),
    ...tool,
    result: zToolResult.optional(),
    isError: z.boolean().optional(),
  }),
  /** An automatic compaction began: `reason` why, `action` the method it picked. */
  z.looseObject({
    type: z.literal("auto_compaction_start"),
    reason: z.string(),
    action: z.string(),
  }),
  /** It ended: the result when it committed, else `aborted` / `skipped` / an `errorMessage`. */
  z.looseObject({
    type: z.literal("auto_compaction_end"),
    action: z.string(),
    result: zCompactionResult.optional(),
    aborted: z.boolean(),
    willRetry: z.boolean(),
    errorMessage: z.string().optional(),
    skipped: z.boolean().optional(),
  }),
  /** A manual compaction (`/compact [mode]`) began; `mode` is the subcommand when one was given. */
  z.looseObject({
    type: z.literal("manual_compaction_start"),
    mode: z.string().optional(),
  }),
  /** It ended: `result` when it committed, else `aborted` / `skipped` / an `errorMessage`. */
  z.looseObject({
    type: z.literal("manual_compaction_end"),
    result: zCompactionResult.optional(),
    aborted: z.boolean(),
    skipped: z.boolean().optional(),
    errorMessage: z.string().optional(),
  }),
]);
export type AgentEvent = z.infer<typeof zAgentEvent>;

const HANDLED: ReadonlySet<string> = new Set(zAgentEvent.options.map((o) => o.shape.type.value));

/** One transcript entry, as `/transcript` returns it and an `entry` frame carries it. */
export type TranscriptEntry = z.output<typeof entryFrame>["data"];
const zAgentFrame = agentFrame.extend({
  data: agentFrame.shape.data.loose().transform((data, ctx): AgentEvent | null => {
    if (!HANDLED.has(data.type)) {
      return null;
    }
    const parsed = zAgentEvent.safeParse(data);
    if (!parsed.success) {
      for (const issue of parsed.error.issues) {
        ctx.addIssue({ code: "custom", message: issue.message, path: issue.path });
      }
      return z.NEVER;
    }
    return parsed.data;
  }),
});

const zSessionEventFrame = z.discriminatedUnion("event", [workspaceFrame, entryFrame, zAgentFrame]);

export type SessionEventFrame = z.output<typeof zSessionEventFrame>;

/** The SSE event names overlordd writes, the `event` of each frame. */
export const FRAME_EVENTS = ["overlord", "entry", "agent"] as const;

/**
 * One SSE message as an `SessionEventFrame`: its event name, its id (only `entry` and `agent` frames carry one; an
 * EventSource repeats the last id it saw on every later message, so a `workspace` frame's is ignored), its JSON data.
 */
export function parseFrame(
  event: string,
  id: string,
  data: string,
): { ok: true; frame: SessionEventFrame } | { ok: false; error: string } {
  let json: unknown;
  try {
    json = JSON.parse(data);
  } catch (thrown) {
    return { error: `${event} frame is not JSON: ${String(thrown)}`, ok: false };
  }
  const parsed = zSessionEventFrame.safeParse(
    event === "overlord" ? { data: json, event } : { data: json, event, id },
  );
  return parsed.success
    ? { frame: parsed.data, ok: true }
    : { error: `${event} frame does not fit: ${z.prettifyError(parsed.error)}`, ok: false };
}
