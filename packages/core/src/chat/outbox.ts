/**
 * What the user sent that the page draws before the agent echoes it: the prompt's own words, in the transcript (or, sent
 * into a running turn, in the queue's strip), until the agent's message or its queue update says it took them. Kept
 * apart from `ChatState`, so a send redraws no transcript row.
 */
import type { PromptBody } from "@overlord/api/client/types.gen";
import type { SessionEventFrame, TranscriptEntry } from "@overlord/api/events";
import { messageEntries, type Queue } from "./fold";

export type Sent = {
  readonly cid: string;
  /** What the prompt carried: a retry posts it again. */
  readonly body: PromptBody;
  /** The entry the agent's echo will be, as the transcript draws it. */
  readonly entry: TranscriptEntry;
  /** The queue a message sent into a running turn waits in; null for one that starts a turn. */
  readonly queue: keyof Queue | null;
  /** In flight, taken by the overlordd and waiting for the agent's echo, or refused. */
  readonly status: "sending" | "sent" | "failed";
  readonly error: string | null;
};

export type Outbox = {
  readonly sent: readonly Sent[];
  /**
   * The sends the agent's queue lists now, oldest first: its queue carries their text alone, so their pictures are
   * drawn from here while it lists them.
   */
  readonly listed: readonly Sent[];
  /** The keys of the agent's messages already matched to a send: one message answers one send. */
  readonly claimed: ReadonlySet<string>;
};

export const EMPTY: Outbox = { claimed: new Set(), listed: [], sent: [] };

/** A skill at the start of a message, `/skill:<name>`, its name running to the first space: the agent's own reading. */
const LEADING_SKILL = /^\/skill:(\S+)/u;
/** A skill inside a message, a word of its own: the agent's `(^|\s)/skill:<name>(?=\s|$)`. */
const INLINE_SKILL = /(^|\s)\/skill:([^\s/]+(?:\/[^\s/]+)?)(?=\s|$)/u;

/** A line the agent runs as a shell command: `!…`, or `$`/`$$` followed by a space or nothing. */
function shellLine(message: string): boolean {
  if (message.startsWith("!")) {
    return true;
  }
  if (!message.startsWith("$") || message.startsWith("${")) {
    return false;
  }
  const after = message.charAt(message.startsWith("$$") ? 2 : 1);
  return after === "" || /\s/u.test(after);
}

/**
 * The skill the agent invokes for `message` (trimmed) and the words it keeps of the rest, as omp's skill command reads
 * it: one at the start, else the first standing as a word of its own in a message that is no command or shell line;
 * the words before and after it joined by one space. Null when it names none.
 */
function skillOf(message: string): { readonly name: string; readonly args: string } | null {
  let from: number;
  let to: number;
  let name: string;
  const leading = LEADING_SKILL.exec(message);
  if (leading?.[1] !== undefined) {
    [from, to, name] = [0, leading[0].length, leading[1]];
  } else if (message.startsWith("/") || shellLine(message)) {
    return null;
  } else {
    const inline = INLINE_SKILL.exec(message);
    if (inline?.[1] === undefined || inline[2] === undefined) {
      return null;
    }
    from = inline.index + inline[1].length;
    to = inline.index + inline[0].length;
    name = inline[2];
  }
  const before = message.slice(0, from).trim();
  const after = message.slice(to).trim();
  return { args: before !== "" && after !== "" ? `${before} ${after}` : before || after, name };
}

/**
 * Whether the agent shows `message` back as the user's words: a plain message or a skill. Any other `/command` is the
 * agent's own and may show nothing, so it is not drawn before it is answered.
 */
export function echoes(message: string): boolean {
  return !message.trim().startsWith("/") || LEADING_SKILL.test(message.trim());
}

/** The entry the agent draws for `body`: its words, a skill as the words around it and its name, its pictures. */
function entryOf(body: PromptBody, at: number): TranscriptEntry {
  const message = body.message.trim();
  const skill = skillOf(message);
  return {
    at,
    id: null,
    key: null,
    role: "user",
    text: skill === null ? message : skill.args,
    ts: null,
    ...(skill === null ? {} : { skill: skill.name }),
    ...(body.images === undefined || body.images.length === 0
      ? {}
      : { images: body.images.map(({ data, mimeType }) => ({ data, mimeType })) }),
  };
}

/**
 * Whether the agent's `entry` is the echo of `sent`: its skill and words, or, for a skill the agent does not know, the
 * plain words typed.
 */
function echoOf(sent: Sent, entry: TranscriptEntry): boolean {
  return (
    (entry.text === sent.entry.text && entry.skill === sent.entry.skill) ||
    (entry.skill === undefined && entry.text === sent.body.message.trim())
  );
}

/** A send of `body` made at `at` (epoch ms), in flight. */
export function sentOf(cid: string, body: PromptBody, at: number): Sent {
  const queue =
    body.streamingBehavior === "steer"
      ? "steering"
      : body.streamingBehavior === "followUp"
        ? "followUp"
        : null;
  return { body, cid, entry: entryOf(body, at), error: null, queue, status: "sending" };
}

function mapSent(box: Outbox, cid: string, change: (sent: Sent) => Sent): Outbox {
  return box.sent.some((s) => s.cid === cid)
    ? { ...box, sent: box.sent.map((s) => (s.cid === cid ? change(s) : s)) }
    : box;
}

export function begin(box: Outbox, sent: Sent): Outbox {
  return { ...box, sent: [...box.sent, sent] };
}

/** The POST answered: taken (`error` null), or refused. A send the agent already echoed is gone and stays so. */
export function settle(box: Outbox, cid: string, error: string | null): Outbox {
  return mapSent(box, cid, (s) =>
    error === null ? { ...s, error: null, status: "sent" } : { ...s, error, status: "failed" },
  );
}

export function retry(box: Outbox, cid: string): Outbox {
  return mapSent(box, cid, (s) => ({ ...s, error: null, status: "sending" }));
}

export function dismiss(box: Outbox, cid: string): Outbox {
  return { ...box, sent: box.sent.filter((s) => s.cid !== cid) };
}

/**
 * The outbox for a conversation read again, `fresh` the entries the read brought that the page had not drawn: a send
 * one of them echoes ends as a frame would have ended it, then what a read cannot answer for stays (a send in flight, a
 * refused one).
 */
export function carry(box: Outbox, fresh: readonly TranscriptEntry[]): Outbox {
  const answered = claimEntries({ claimed: new Set(), listed: box.listed, sent: box.sent }, fresh);
  return {
    claimed: new Set(),
    listed: box.listed,
    sent: answered.sent.filter((s) => s.status !== "sent"),
  };
}

function claimEntries(box: Outbox, entries: readonly TranscriptEntry[]): Outbox {
  let { claimed, sent } = box;
  for (const entry of entries) {
    if (entry.role !== "user" || entry.key === null || claimed.has(entry.key)) {
      continue;
    }
    claimed = new Set(claimed).add(entry.key);
    const at = sent.findIndex((s) => echoOf(s, entry));
    if (at !== -1) {
      sent = sent.toSpliced(at, 1);
    }
  }
  return claimed === box.claimed && sent === box.sent ? box : { ...box, claimed, sent };
}

/**
 * The sends the agent's `queue` now holds, which draw there from now on: each queued line answers one send, the sends
 * already listed first. A listed send the queue no longer holds left it.
 */
function dequeue(box: Outbox, queue: Queue): Outbox {
  const left = { followUp: [...queue.followUp], steering: [...queue.steering] };
  const take = (s: Sent): boolean => {
    if (s.queue === null) {
      return false;
    }
    const at = left[s.queue].findIndex((m) => m.trim() === s.body.message.trim());
    if (at === -1) {
      return false;
    }
    left[s.queue].splice(at, 1);
    return true;
  };
  const listed = box.listed.filter(take);
  const sent = box.sent.filter((s) => {
    if (s.status === "failed" || !take(s)) {
      return true;
    }
    listed.push(s);
    return false;
  });
  return sent.length === box.sent.length && listed.length === box.listed.length
    ? box
    : { ...box, listed, sent };
}

/** The pictures of each line of the agent's `queue` of `kind`, as its listed sends carried them; none for a line no send of this page answers. */
export function queuedImages(
  listed: readonly Sent[],
  kind: keyof Queue,
  texts: readonly string[],
): readonly (PromptBody["images"] | undefined)[] {
  const left = listed.filter((s) => s.queue === kind);
  return texts.map((text) => {
    const at = left.findIndex((s) => s.body.message.trim() === text.trim());
    if (at === -1) {
      return undefined;
    }
    const [s] = left.splice(at, 1);
    return s?.body.images;
  });
}

/** The box after `frame`: a message of the user's answers a send, the queue holding one ends its wait. */
export function claim(box: Outbox, frame: SessionEventFrame): Outbox {
  if (box.sent.length === 0 && box.listed.length === 0) {
    return box;
  }
  switch (frame.event) {
    case "entry":
      return claimEntries(box, [frame.data]);
    case "agent": {
      const event = frame.data;
      if (event === null) {
        return box;
      }
      switch (event.type) {
        case "message_start":
        case "message_end":
          return claimEntries(box, messageEntries(event.message));
        case "queue_update":
          return dequeue(box, { followUp: event.followUp, steering: event.steering });
        case "agent_end": {
          // The turn is over: what it took was echoed by now, and nothing more will be.
          const sent = box.sent.filter((s) => s.status !== "sent");
          return sent.length === box.sent.length ? box : { ...box, sent };
        }
        default:
          return box;
      }
    }
    default:
      return box;
  }
}
