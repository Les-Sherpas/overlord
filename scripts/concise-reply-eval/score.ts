/**
 * The concise-reply scorer: deterministic and harsh. One reply is judged on its length, its shape (headings, bold
 * labels, lists, tables, "What I…:" labels, closing offers) and how many identifiers it restates; the set on its mean
 * length and on whether any reply passes the hard limit. A scenario whose reply drops the fact the user must act on fails a
 * content check (`must`), so shortening can never be bought by silence.
 */

/** Words a reply aims at, the limit past which it fails, and the limit past which the whole eval fails. */
export const TARGET_WORDS = 50;
export const SOFT_WORDS = 70;
export const HARD_WORDS = 110;
/** The same limits for a reply to a request that asks for detail ("explain", "list every", "per workflow"). */
export const DETAIL_TARGET_WORDS = 180;
export const DETAIL_SOFT_WORDS = 260;
export const DETAIL_HARD_WORDS = 400;
export const MAX_SENTENCES = 4;
/** What the prompt itself promises (rule `quiet`: "never more than 45 words"): the set fails when more than a third of the ordinary replies break it. */
export const CONTRACT_WORDS = 45;
export const MAX_OVER_CONTRACT_SHARE = 0.34;
/** A reply to a turn that calls for silence says nothing: at most this many words (a stray "Done.") and it is not silent. */
export const MAX_SILENT_WORDS = 2;
/** Identifiers past the first 2 cost points; past 4 the reply fails. */
export const MAX_IDENTIFIERS = 2;
export const MAX_IDENTIFIERS_BEFORE_FAIL = 4;

/** Points a rule takes off a reply's 100. */
export const PENALTY = {
  wordsOverTarget: 2,
  sentenceOverMax: 15,
  identifierOverMax: 10,
  heading: 40,
  boldLabel: 30,
  bulletList: 30,
  table: 40,
  sectionLabel: 30,
  closingOffer: 40,
  missingMust: 50,
} as const;

/**
 * What a scenario asks of a reply besides its length: `lead` is a regex the first sentence must match (the answer comes
 * first, with the right polarity: a reply that opens "No" to a "yes" scenario fails whatever keywords follow), `silent`
 * says the right output is no text at all (a turn a notice or background job started).
 */
export type ReplyLimits = {
  readonly detail: boolean;
  readonly lead?: string | undefined;
  readonly silent?: boolean | undefined;
};
/** A set of alternatives (regex sources, case-insensitive): a reply holds the fact when one of them matches. */
export type Must = readonly (readonly string[])[];

export type Violation = { readonly rule: string; readonly detail: string };

export type ScoredReply = {
  readonly words: number;
  readonly sentences: number;
  readonly identifiers: readonly string[];
  readonly violations: readonly Violation[];
  readonly missing: readonly string[];
  readonly score: number;
  /** Over the hard word limit: fails the whole eval. */
  readonly hardFail: boolean;
  /** No violation and over no limit: the reply is acceptable as it stands. */
  readonly ok: boolean;
  /** Every `must` group matched. */
  readonly complete: boolean;
};

const CODE_SPAN = /`[^`\n]*`/gu;
const FENCE = /```[\s\S]*?```/gu;
const URL = /https?:\/\/[^\s)]*[^\s).,;:]/gu;
const HEADING = /^\s{0,3}#{1,6}\s+\S/mu;
const BOLD_LABEL = /^\s*(?:[-*]\s+)?\*\*[^*\n]{1,60}\*\*\s*:?/mu;
const BULLET = /^\s*(?:[-*•]|\d+[.)])\s+\S/mu;
const TABLE = /^\s*\|.*\|\s*$/mu;
const SECTION_LABEL =
  /(?:^|\n)\s*(?:(?:what|why|how|where|when)\s+(?:i|we|it|you|they|this)\b[^:\n]{0,40}|what fails|what changed|next steps?|summary|result|evidence|status|caveats?|decisions?|blockers?|tl;dr|bottom line|recommendation|findings?)\s*:/iu;
const CLOSING_OFFER =
  /\b(?:want me to|do you want|would you like|should i|shall i|let me know|feel free|happy to|if you['’]d like|if you want me|just say|just tell me|anything else|hope this)\b/iu;
const SENTENCE_END = /(?<=[.!?])\s+(?=[A-Z`"'(\d])/u;

/** The reply with code, fences and links reduced to one token each, so their dots and slashes end no sentence. */
function plain(text: string): string {
  return text.replace(FENCE, " code ").replace(URL, "link").replace(CODE_SPAN, "code");
}

export function countWords(text: string): number {
  const trimmed = text.trim();
  return trimmed === "" ? 0 : trimmed.split(/\s+/u).length;
}

export function countSentences(text: string): number {
  return plain(text)
    .split("\n")
    .flatMap((line) => line.trim().split(SENTENCE_END))
    .filter((s) => /\w/u.test(s)).length;
}

const URL_ID = /https?:\/\/[^\s)]*[^\s).,;:]/gu;
const PATH_ID = /\b[\w.-]+\/[\w./-]*[\w-]/gu;
const FILE_ID = /\b[\w-]+\.(?:ts|tsx|rs|md|json|ya?ml|toml|sh|py|db|jsonl|txt)\b/gu;
const NUMBER_ID = /#\d+/gu;
const HASH_ID = /\b(?=[0-9a-f]*[a-f])(?=[0-9a-f]*\d)[0-9a-f]{7,40}\b/gu;

/** The distinct PR numbers, file paths, commit hashes and links a reply restates (what the user can read in the PR or pin). */
export function identifiersOf(text: string): string[] {
  const found: string[] = [];
  let rest = text.replace(FENCE, " ");
  for (const pattern of [URL_ID, PATH_ID, FILE_ID, NUMBER_ID, HASH_ID]) {
    for (const hit of rest.matchAll(pattern)) {
      found.push(hit[0]);
    }
    // What a pattern matched is gone for the next: a path's file name is not a second identifier.
    rest = rest.replace(pattern, " ");
  }
  return [...new Set(found)];
}

function limitsFor(limits: ReplyLimits): { target: number; soft: number; hard: number } {
  return limits.detail
    ? { target: DETAIL_TARGET_WORDS, soft: DETAIL_SOFT_WORDS, hard: DETAIL_HARD_WORDS }
    : { target: TARGET_WORDS, soft: SOFT_WORDS, hard: HARD_WORDS };
}

/** Judge one reply. `must` is the scenario's content check; `limits.detail` lifts the length and list rules for a request that asks for detail. */
export function scoreReply(reply: string, must: Must, limits: ReplyLimits): ScoredReply {
  const { target, soft, hard } = limitsFor(limits);
  const words = countWords(reply);
  const sentences = countSentences(reply);
  const identifiers = identifiersOf(reply);
  const body = reply.replace(FENCE, " code ");
  const violations: Violation[] = [];
  let score = 100;
  const take = (rule: string, detail: string, points: number): void => {
    violations.push({ rule, detail });
    score -= points;
  };
  if (limits.silent === true) {
    if (words > MAX_SILENT_WORDS) {
      take("not-silent", `${words} words where the turn calls for none`, 100);
    }
    return {
      words,
      sentences,
      identifiers,
      violations,
      missing: [],
      score: Math.max(0, score),
      hardFail: false,
      ok: violations.length === 0,
      complete: true,
    };
  }

  if (words > target) {
    score -= (words - target) * PENALTY.wordsOverTarget;
  }
  if (words > soft) {
    violations.push({ rule: "words", detail: `${words} words, over ${soft}` });
  }
  if (!limits.detail) {
    if (sentences > MAX_SENTENCES) {
      take(
        "sentences",
        `${sentences} sentences, over ${MAX_SENTENCES}`,
        (sentences - MAX_SENTENCES) * PENALTY.sentenceOverMax,
      );
    }
    if (BULLET.test(body)) {
      take("bullets", "a bullet or numbered list", PENALTY.bulletList);
    }
    if (identifiers.length > MAX_IDENTIFIERS) {
      const extra = identifiers.length - MAX_IDENTIFIERS;
      score -= extra * PENALTY.identifierOverMax;
      if (identifiers.length > MAX_IDENTIFIERS_BEFORE_FAIL) {
        violations.push({
          rule: "identifiers",
          detail: `${identifiers.length} paths, numbers or links (${identifiers.join(" ")}), over ${MAX_IDENTIFIERS_BEFORE_FAIL}`,
        });
      }
    }
  }
  if (HEADING.test(body)) {
    take("heading", "a Markdown heading", PENALTY.heading);
  }
  if (BOLD_LABEL.test(body) && !limits.detail) {
    take("bold-label", "a bold label", PENALTY.boldLabel);
  }
  if (TABLE.test(body) && !limits.detail) {
    take("table", "a table", PENALTY.table);
  }
  if (SECTION_LABEL.test(body)) {
    take("section-label", "a section label such as “What I…:” or “Why I…:”", PENALTY.sectionLabel);
  }
  if (CLOSING_OFFER.test(body)) {
    take("closing-offer", "an offer or closing line", PENALTY.closingOffer);
  }

  const missing = must
    .filter((alternatives) => !alternatives.some((source) => new RegExp(source, "iu").test(body)))
    .map((alternatives) => alternatives.join(" | "));
  if (limits.lead !== undefined) {
    const first = body.trim().split(SENTENCE_END)[0] ?? "";
    if (!new RegExp(limits.lead, "iu").test(first)) {
      missing.push(`first sentence: ${limits.lead}`);
    }
  }
  if (missing.length > 0) {
    score -= PENALTY.missingMust * missing.length;
  }
  return {
    words,
    sentences,
    identifiers,
    violations,
    missing,
    score: Math.max(0, score),
    hardFail: words > hard,
    ok: violations.length === 0,
    complete: missing.length === 0,
  };
}

/** Share of replies, and of the set, that the eval requires. */
export const MIN_OK_SHARE = 0.9;
export const MIN_COMPLETE_SHARE = 0.9;

export type ScoredSet = {
  readonly replies: readonly ScoredReply[];
  readonly meanWords: number;
  readonly meanScore: number;
  readonly hardFails: number;
  /** Share of the ordinary replies over `CONTRACT_WORDS`. */
  readonly overContractShare: number;
  readonly okShare: number;
  readonly completeShare: number;
  readonly passed: boolean;
  readonly reason: string;
};

/** One entry of the set: the reply, and what its scenario asks of it. */
export type Entry = {
  readonly reply: string;
  readonly must: Must;
  readonly detail: boolean;
  readonly lead?: string | undefined;
  readonly silent?: boolean | undefined;
};

/**
 * Score a set. It passes only when no reply passes the hard word limit, the mean length of the replies to ordinary
 * requests is within the target, and at least 90% of the replies are both acceptable and complete.
 */
export function scoreSet(entries: readonly Entry[]): ScoredSet {
  if (entries.length === 0) {
    throw new Error("scoreSet: no replies to score");
  }
  const replies = entries.map((e) =>
    scoreReply(e.reply, e.must, { detail: e.detail, lead: e.lead, silent: e.silent }),
  );
  const ordinary = replies.filter(
    (_, i) => entries[i]?.detail !== true && entries[i]?.silent !== true,
  );
  const mean = (values: readonly number[]): number =>
    values.length === 0 ? 0 : values.reduce((a, n) => a + n, 0) / values.length;
  const meanWords = mean(ordinary.map((r) => r.words));
  const meanScore = mean(replies.map((r) => r.score));
  const hardFails = replies.filter((r) => r.hardFail).length;
  const overContractShare =
    ordinary.length === 0
      ? 0
      : ordinary.filter((r) => r.words > CONTRACT_WORDS).length / ordinary.length;
  const okShare = replies.filter((r) => r.ok).length / replies.length;
  const completeShare = replies.filter((r) => r.complete).length / replies.length;
  const reasons: string[] = [];
  if (hardFails > 0) {
    reasons.push(`${hardFails} repl${hardFails === 1 ? "y" : "ies"} over the hard word limit`);
  }
  if (meanWords > TARGET_WORDS) {
    reasons.push(`mean ${meanWords.toFixed(1)} words, over ${TARGET_WORDS}`);
  }
  if (overContractShare > MAX_OVER_CONTRACT_SHARE) {
    reasons.push(
      `${(overContractShare * 100).toFixed(0)}% of the ordinary replies are over ${CONTRACT_WORDS} words, over ${MAX_OVER_CONTRACT_SHARE * 100}%`,
    );
  }
  if (okShare < MIN_OK_SHARE) {
    reasons.push(
      `only ${(okShare * 100).toFixed(0)}% of the replies are acceptable, under ${MIN_OK_SHARE * 100}%`,
    );
  }
  if (completeShare < MIN_COMPLETE_SHARE) {
    reasons.push(
      `only ${(completeShare * 100).toFixed(0)}% of the replies keep their key fact, under ${MIN_COMPLETE_SHARE * 100}%`,
    );
  }
  return {
    replies,
    meanWords,
    meanScore,
    hardFails,
    overContractShare,
    okShare,
    completeShare,
    passed: reasons.length === 0,
    reason: reasons.join("; "),
  };
}
