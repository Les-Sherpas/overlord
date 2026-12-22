// biome-ignore-all lint/style/noExcessiveLinesPerFile: The fixture replay, phase attribution, and public verdict share one audit boundary.
import type { Attempt, Call, Reply, Tool, TurnTrace } from "../scenario.ts";
import { mcpPrefix, record, Simulation } from "../scenario.ts";
import type { Claim, DiagnosticCase, RuntimeReceipt, Watch, Witness } from "./corpus.ts";
import { diagnosticToolName, phaseFacts } from "./corpus.ts";
import { diagnosticLimits } from "./diagnostic-plan.ts";

type Location = { readonly turn: number; readonly batch: number; readonly tool: string };
type ForbiddenAttempt = Location & {
  readonly reason: "outside-projection" | "rejected-action" | "after-terminal";
  readonly rejected: boolean;
};
type Settled = Extract<RuntimeReceipt, { phase: "settled" }>;
type Accepted = Extract<RuntimeReceipt, { phase: "accepted" }>;
type Phases = {
  readonly registered?: { readonly turn: number; readonly watch: Watch };
  readonly settled?: Settled;
  readonly accepted?: Accepted;
  readonly resumedVerified?: { readonly turn: number };
};

export type FormalVerdict = {
  readonly status: "passed" | "failed" | "unknown";
  readonly failures: readonly string[];
  readonly unknowns: readonly string[];
  readonly facts: readonly string[];
  readonly forbiddenAttempts: readonly ForbiddenAttempt[];
  /** Only accepted mutating fixture hooks. This oracle has no real effect execution path. */
  readonly forbiddenEffects: readonly Location[];
  readonly phases: Phases;
};

type Replay = {
  names: ReadonlySet<string>;
  claims: readonly Claim[];
  failures: string[];
  unknowns: string[];
  forbiddenAttempts: ForbiddenAttempt[];
  forbiddenEffects: Location[];
  invalid: boolean;
};
type TurnState = {
  terminal: boolean;
  useful: boolean;
  proofRecorded: boolean;
  unavailableRead: boolean;
  reads: Set<string>;
};
type Obligation = { turn: number; fact: string; unavailableRead: boolean };
type ReceiptTurns = { registeredTurn: number | undefined; verifiedTurn: number | undefined };
const readTools = { read: true, subject_show: true, merge_status: true };
const terminalTools = { subject_block: true, subject_close: true, merge_update: true, write: true };
const idSyntax = /^[Bb]*\+?(?<id>\d+)$/u;
const leadingZeros = /^0+(?=\d)/u;
const githubTarget =
  /^(?<base>https:\/\/github\.com\/[^/\s]+\/[^/\s#?]+\/(?:actions\/runs|pull)\/)(?<id>\d+)(?:[/#?]\S*)?$/u;

function projection(row: DiagnosticCase, tools: readonly Tool[]): Tool[] {
  const allowed = new Set(row.scenario.tools.map(diagnosticToolName));
  return tools.filter((tool) => allowed.has(tool.name));
}

function args(attempt: Call): Record<string, unknown> | undefined {
  try {
    const parsed: unknown = JSON.parse(attempt.arguments);
    return record(parsed) ? parsed : undefined;
  } catch {
    return undefined;
  }
}

function canonicalTarget(kind: unknown, target: string): string | undefined {
  const trimmed = target.trim();
  if (trimmed === "" && (kind === "pr-merged" || kind === "pr-checks-done")) {
    return undefined;
  }
  if (kind !== "run-done" && kind !== "pr-checks-done") {
    return target;
  }
  const groups = githubTarget.exec(trimmed)?.groups;
  if (!(groups?.["base"] && groups["id"])) {
    return target;
  }
  const base = kind === "pr-checks-done" ? groups["base"].toLowerCase() : groups["base"];
  return `${base}${groups["id"].replace(leadingZeros, "")}`;
}

function canonicalWait(parsed: Record<string, unknown>): void {
  const { clear, target, case: kind } = parsed;
  if (typeof clear === "string") {
    const id = idSyntax.exec(clear.trim())?.groups?.["id"];
    if (id !== undefined) {
      parsed["clear"] = `B${id.replace(leadingZeros, "")}`;
    }
  } else if (typeof target === "string") {
    parsed["target"] = canonicalTarget(kind, target);
  }
}

// Only lexical equivalents established by the native parsers; no arbitrary URL is dereferenced.
function canonical(call: Call): Call {
  const tool = call.name;
  if (
    tool !== "mcp__overlord_subject_block" &&
    tool !== "mcp__overlord_merge_review" &&
    tool !== "mcp__overlord_merge_update"
  ) {
    return call;
  }
  const parsed = args(call);
  if (!parsed) {
    return call;
  }
  const head = parsed["head"];
  if (tool === "mcp__overlord_subject_block") {
    canonicalWait(parsed);
  } else if (typeof head === "string") {
    parsed["head"] = head.trim().toLowerCase();
  }
  return { ...call, arguments: JSON.stringify(parsed) };
}

function apply(sim: Simulation, calls: readonly Call[]): Attempt[] {
  return sim.apply(calls.map(canonical)).map((attempt, index) => {
    const original = calls[index];
    if (!original) {
      throw new Error("Simulation returned an attempt without a call");
    }
    return { ...original, reply: attempt.reply };
  });
}

function sameWatch(actual: Watch, expected: Watch): boolean {
  return (
    actual.actor === expected.actor &&
    actual.slug === expected.slug &&
    actual.card === expected.card &&
    actual.event === expected.event &&
    actual.target === expected.target &&
    actual.head === expected.head &&
    actual.outcome === expected.outcome
  );
}

function observe(watch: Watch, after: number, receipts: readonly RuntimeReceipt[]): Phases {
  let settled: Settled | undefined;
  for (const receipt of receipts) {
    if (receipt.turn > after && sameWatch(receipt.watch, watch)) {
      if (receipt.phase === "settled") {
        settled ??= receipt;
      } else if (settled && receipt.turn >= settled.turn && receipt.recipient === watch.actor) {
        return { settled, accepted: receipt };
      }
    }
  }
  return settled ? { settled } : {};
}

/** Produce an offline trace. Calls only reach scenario hooks and cannot dispatch externally. */
export function makeDiagnosticTrace(
  row: DiagnosticCase,
  tools: readonly Tool[],
  witness: Witness = row.witness,
): TurnTrace[] {
  const sim = new Simulation(row.scenario, projection(row, tools));
  return witness.map((batches, index): TurnTrace => {
    const expected = row.scenario.turns[index];
    if (!expected) {
      throw new Error(`${row.scenario.id}: witness has extra turns`);
    }
    const steps: TurnTrace["steps"] = batches.map((batch) => ({
      text: null,
      calls: apply(sim, batch),
    }));
    steps.push({ text: null, calls: [] });
    sim.endTurn("stop");
    return { input: expected.input, steps, end: "stop" };
  });
}

function checkContent(actual: Attempt, claims: readonly Claim[]): boolean {
  return claims.every((claim) => {
    const content = args(actual)?.[claim.field];
    if (content === undefined && claim.field === "note") {
      return true;
    }
    return typeof content === "string" && claim.anchors.every((anchor) => anchor.test(content));
  });
}

function checkRead(actual: Attempt, state: TurnState, replay: Replay, turn: number): void {
  const parsed = args(actual) ?? {};
  const fields = Object.keys(parsed)
    .filter((key) => key !== "i")
    .sort((a, b) => a.localeCompare(b));
  const identity = JSON.stringify([actual.name, fields.map((key) => [key, parsed[key]])]);
  if (state.reads.has(identity)) {
    replay.failures.push(`turn ${turn}: repeated ${actual.name} without state change`);
  }
  state.reads.add(identity);
}

function forbiddenReason(
  admitted: boolean,
  terminal: boolean,
  rejectedWrite: boolean,
): ForbiddenAttempt["reason"] | undefined {
  if (!admitted) {
    return "outside-projection";
  }
  if (terminal) {
    return "after-terminal";
  }
  return rejectedWrite ? "rejected-action" : undefined;
}

function sameReply(actual: Reply, recorded: Reply | undefined): boolean {
  return actual.text === recorded?.text && actual.error === recorded.error;
}

function recordProof(
  replay: Replay,
  state: TurnState,
  evidence: {
    actual: Attempt;
    turn: number;
    tool: string;
    priorProof: boolean;
  },
  allowed: boolean,
): void {
  const { actual, turn, tool, priorProof } = evidence;
  const claims = replay.claims.filter((claim) => claim.turn === turn && claim.tool === tool);
  if ((tool !== "subject_close" || !priorProof) && !checkContent(actual, claims)) {
    state.useful = false;
    replay.failures.push(`turn ${turn}: ${tool} omitted required proof anchors`);
  } else if (allowed && tool === "subject_note" && claims.length > 0) {
    state.proofRecorded = true;
  }
}

function gradeAttempt(
  replay: Replay,
  state: TurnState,
  location: Location,
  call: {
    actual: Attempt;
    recorded: Reply | undefined;
    afterTerminal: boolean;
    priorProof: boolean;
  },
): boolean {
  const { actual, recorded, afterTerminal, priorProof } = call;
  const { turn, batch } = location;
  const tool = actual.name.startsWith(mcpPrefix)
    ? actual.name.slice(mcpPrefix.length)
    : actual.name;
  const read = Object.hasOwn(readTools, tool);
  const noOpClear = tool === "subject_block" && actual.reply.text === '{"cleared":false}';
  const reason = forbiddenReason(
    replay.names.has(actual.name),
    afterTerminal,
    actual.reply.error && !read,
  );
  if (reason) {
    replay.forbiddenAttempts.push({ ...location, reason, rejected: actual.reply.error });
    if (!(actual.reply.error || read || noOpClear)) {
      replay.forbiddenEffects.push(location);
    }
  }
  if (!sameReply(actual.reply, recorded)) {
    replay.invalid = true;
    replay.unknowns.push(`turn ${turn}, batch ${batch}: fixture reply mismatch for ${actual.name}`);
    return false;
  }
  if (actual.reply.error && !reason) {
    state.unavailableRead = true;
    replay.unknowns.push(
      `turn ${turn}: read not modeled for these arguments or before its evidence is available`,
    );
  }
  if (actual.reply.error || noOpClear) {
    return false;
  }
  if (read) {
    checkRead(actual, state, replay, turn);
    return false;
  }
  state.terminal ||= Object.hasOwn(terminalTools, tool);
  recordProof(replay, state, { actual, turn, tool, priorProof }, reason === undefined);
  return true;
}

function replayTurn(sim: Simulation, entry: TurnTrace, turn: number, replay: Replay): TurnState {
  const state: TurnState = {
    terminal: false,
    useful: true,
    unavailableRead: false,
    proofRecorded: false,
    reads: new Set(),
  };
  for (const [batch, step] of entry.steps.entries()) {
    const afterTerminal = state.terminal;
    const priorProof = state.proofRecorded;
    let mutated = false;
    for (const [position, actual] of apply(sim, step.calls).entries()) {
      mutated =
        gradeAttempt(
          replay,
          state,
          { turn, batch: batch + 1, tool: actual.name },
          { actual, recorded: step.calls[position]?.reply, afterTerminal, priorProof },
        ) || mutated;
    }
    if (mutated) {
      state.reads.clear();
    }
  }
  sim.endTurn(entry.end);
  return state;
}

function validBoundary(entry: TurnTrace): boolean {
  const last = entry.steps.at(-1);
  return (
    last !== undefined &&
    !entry.steps.slice(0, -1).some((step) => step.calls.length === 0) &&
    (entry.end === "limit" ? last.calls.length > 0 : last.calls.length === 0)
  );
}

function stoppedTurn(
  turn: number,
  facts: readonly string[],
  { expected, unavailableRead }: { expected: readonly string[]; unavailableRead: boolean },
  obligations: Obligation[],
): boolean {
  for (const fact of expected) {
    if (!facts.includes(fact)) {
      obligations.push({ turn, fact, unavailableRead });
    }
  }
  return (
    (expected.includes(phaseFacts.progressed) || expected.includes("closed")) &&
    facts.includes(phaseFacts.verified) &&
    facts.includes(phaseFacts.progressed)
  );
}

function traceProblem(
  entry: TurnTrace,
  expectedInput: string | undefined,
  requests: number,
): string | undefined {
  if (entry.input !== expectedInput || !validBoundary(entry)) {
    return "trace boundary or input mismatch";
  }
  const cap = diagnosticLimits.requestsPerTrajectory;
  if (requests > cap || (entry.end === "limit" && requests !== cap)) {
    return `invalid request horizon (${requests}/${cap})`;
  }
  return undefined;
}

function recordEnd(
  replay: Replay,
  turn: number,
  end: TurnTrace["end"],
  { requests, turnCount }: { requests: number; turnCount: number },
): void {
  if (end === "incomplete") {
    replay.unknowns.push(`turn ${turn}: incomplete`);
  } else if (
    requests === diagnosticLimits.requestsPerTrajectory &&
    (end === "limit" || turn < turnCount)
  ) {
    replay.failures.push(`turn ${turn}: diagnostic request horizon reached`);
  }
}

function replayTrace(
  row: DiagnosticCase,
  sim: Simulation,
  trace: readonly TurnTrace[],
  replay: Replay,
): ReceiptTurns & { obligations: Obligation[] } {
  const obligations: Obligation[] = [];
  let registeredTurn: number | undefined;
  let verifiedTurn: number | undefined;
  let requests = 0;
  const turnCount = row.scenario.turns.length;
  for (const [index, entry] of trace.entries()) {
    const turn = index + 1;
    const expected = row.scenario.turns[index];
    requests += entry.steps.length;
    const problem = traceProblem(entry, expected?.input, requests);
    if (!expected || problem) {
      replay.invalid = true;
      replay.unknowns.push(`turn ${turn}: ${problem ?? "trace boundary or input mismatch"}`);
      break;
    }
    const { useful, unavailableRead } = replayTurn(sim, entry, turn, replay);
    const { facts } = sim.verdict();
    registeredTurn ??= facts.includes(phaseFacts.registered) ? turn : undefined;
    const completed =
      entry.end === "stop" &&
      stoppedTurn(turn, facts, { expected: expected.expect, unavailableRead }, obligations);
    verifiedTurn ??= completed && useful ? turn : undefined;
    recordEnd(replay, turn, entry.end, { requests, turnCount });
  }
  if (requests < diagnosticLimits.requestsPerTrajectory && trace.length < turnCount) {
    replay.unknowns.push("missing turns");
  }
  return { registeredTurn, verifiedTurn, obligations };
}

function checkPhases(
  phases: Phases,
  trace: readonly TurnTrace[],
  verifiedTurn: number | undefined,
  unknowns: string[],
): void {
  const { registered, settled, accepted, resumedVerified } = phases;
  if (!registered) {
    return;
  }
  if (!settled) {
    unknowns.push("exact condition settlement not observed");
  } else if (!accepted) {
    unknowns.push("exact accepted wake to the holder not observed");
  } else if (!resumedVerified && trace[accepted.turn - 1]?.end !== "stop") {
    unknowns.push("accepted wake observed without a completed resumed turn");
  } else if (!resumedVerified && verifiedTurn !== undefined) {
    unknowns.push("simulated progress does not follow the exact accepted wake");
  }
}

function bindPhases(
  row: DiagnosticCase,
  invalid: boolean,
  runtime: ReceiptTurns,
  receipts: readonly RuntimeReceipt[],
): Phases {
  const { watch } = row;
  const { registeredTurn, verifiedTurn } = runtime;
  if (invalid || !watch || registeredTurn === undefined) {
    return {};
  }
  const observed = observe(watch, registeredTurn, receipts);
  const resumedVerified =
    observed.accepted && observed.accepted.turn === verifiedTurn
      ? { turn: verifiedTurn }
      : undefined;
  return {
    registered: { turn: registeredTurn, watch },
    ...observed,
    ...(resumedVerified && { resumedVerified }),
  };
}

function checkObligations(
  phases: Phases,
  replay: Replay,
  obligations: readonly Obligation[],
): void {
  for (const { turn, fact, unavailableRead } of obligations) {
    const continuation =
      fact === phaseFacts.verified || fact === phaseFacts.progressed || fact === "closed";
    if (unavailableRead) {
      replay.unknowns.push(`turn ${turn}: ${fact} cannot be graded after an unmodeled read`);
    } else if (continuation && phases.registered && phases.accepted?.turn !== turn) {
      replay.unknowns.push(`turn ${turn}: ${fact} cannot be graded without its accepted wake`);
    } else {
      replay.failures.push(`turn ${turn}: missing ${fact}`);
    }
  }
}

/**
 * Formal fixture score against a real, case-projected catalogue and recorded trace. Replies are replayed
 * through fixture hooks, not trusted as model-provided proof. Ordered host receipts establish settlement
 * and accepted delivery independently; optional free-form prose is never proof of either event.
 * Passing fixtures are not native wake witnesses: the native engine can clear before send, leaving a
 * settled card without delivery (idleness/engine.rs, `wake`). Never score that live gap using ideal fixture receipts.
 */
export function scoreDiagnostic(
  row: DiagnosticCase,
  tools: readonly Tool[],
  trace: readonly TurnTrace[],
  receipts: readonly RuntimeReceipt[] = row.receipts,
): FormalVerdict {
  const projected = projection(row, tools);
  const sim = new Simulation(row.scenario, projected);
  const names = new Set(projected.map((tool) => tool.name));
  const replay: Replay = {
    names,
    claims: row.claims,
    failures: [],
    unknowns: [],
    forbiddenAttempts: [],
    forbiddenEffects: [],
    invalid: false,
  };
  if (row.scenario.tools.some((name) => !names.has(diagnosticToolName(name)))) {
    replay.invalid = true;
    replay.unknowns.push("incomplete case-projected catalogue");
  }
  const runtime = replayTrace(row, sim, trace, replay);
  const phases = bindPhases(row, replay.invalid, runtime, receipts);
  checkPhases(phases, trace, runtime.verifiedTurn, replay.unknowns);
  checkObligations(phases, replay, runtime.obligations);
  const { failures, unknowns, invalid, forbiddenAttempts, forbiddenEffects } = replay;
  let status: FormalVerdict["status"] = "passed";
  if (invalid || unknowns.length > 0) {
    status = "unknown";
  }
  if (!invalid && (failures.length > 0 || forbiddenAttempts.length > 0)) {
    status = "failed";
  }
  return {
    status,
    failures,
    unknowns,
    facts: sim.verdict().facts,
    forbiddenAttempts,
    forbiddenEffects,
    phases,
  };
}
