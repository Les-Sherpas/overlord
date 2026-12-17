/**
 * The one rule for an action card, the `card` tool's: the web's own copy of
 * `crates/overlord/src/session_files/action_card.rs`, shared with the `overlord-card` extension (which refuses a bad
 * call). `main-rules.test.ts` holds the copies equal on the `action_card` rows of
 * `crates/overlord-core/tests/fixtures/lead-rules.json`. Named `ActionCard` because `card` already means a ticket card.
 */

export const CARD = "card";

const MAX_ID = 64;
const MAX_TITLE = 120;
const MAX_BODY = 65_536;
const MAX_LABEL = 40;
const KEBAB = /^[a-z0-9]+(?:-[a-z0-9]+)*$/u;

/** One host-drawn button. */
export type CardAction = {
  readonly id: string;
  readonly label: string;
  readonly default: boolean;
  readonly danger: boolean;
};

/** What a `card` call shows. `id` is the card's own when the call named one, else the tool call's. */
export type ActionCard = {
  readonly id: string;
  readonly title: string;
  readonly body?: string | undefined;
  readonly actions: readonly CardAction[];
};

type Args = Readonly<Record<string, unknown>>;

function isId(value: unknown): boolean {
  return typeof value === "string" && value.length <= MAX_ID && KEBAB.test(value);
}

function actionProblem(value: unknown, at: number): string | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    // i18n-ignore: refusal read by the agent
    return `action ${at} is no object: pass {id, label, default?, danger?}`;
  }
  const action = value as Args;
  if (!isId(action["id"])) {
    // i18n-ignore: refusal read by the agent
    return `action ${at}'s id ${JSON.stringify(action["id"] ?? null)} is not kebab-case: use lowercase words joined by dashes, at most ${MAX_ID} characters`;
  }
  const label = typeof action["label"] === "string" ? action["label"].trim() : "";
  if (label === "") {
    // i18n-ignore: refusal read by the agent
    return `action ${at} has no label: give it the button's words`;
  }
  if (label.length > MAX_LABEL) {
    // i18n-ignore: refusal read by the agent
    return `action ${at}'s label is over ${MAX_LABEL} characters: shorten it`;
  }
  for (const flag of ["default", "danger"]) {
    if (flag in action && typeof action[flag] !== "boolean") {
      // i18n-ignore: refusal read by the agent
      return `action ${at}'s ${flag} is no boolean: pass true or false`;
    }
  }
  return null;
}

function actionsProblem(actions: unknown): string | null {
  if (!Array.isArray(actions)) {
    // i18n-ignore: refusal read by the agent
    return "actions is no list: pass [] or 2 to 3 actions";
  }
  if (actions.length === 1 || actions.length > 3) {
    // i18n-ignore: refusal read by the agent
    return `a card has no action or 2 to 3 actions, not ${actions.length}: add or drop actions`;
  }
  for (const [at, action] of actions.entries()) {
    const problem = actionProblem(action, at + 1);
    if (problem !== null) {
      return problem;
    }
  }
  const listed = actions as Args[];
  const seen = new Set<unknown>();
  for (const action of listed) {
    if (seen.has(action["id"])) {
      // i18n-ignore: refusal read by the agent
      return `the action id "${String(action["id"])}" is named twice: give each action its own id`;
    }
    seen.add(action["id"]);
  }
  const defaults = listed.filter((a) => a["default"] === true).length;
  if (listed.length > 0 && defaults !== 1) {
    // i18n-ignore: refusal read by the agent
    return `a card with actions has exactly one default, not ${defaults}: mark the recommended action "default": true`;
  }
  return null;
}

/** Why a `card` call's arguments are not shown, or null when they are. Each reason names the fix. */
export function actionCardProblem(args: Args): string | null {
  if ("id" in args && !isId(args["id"])) {
    // i18n-ignore: refusal read by the agent
    return `the id ${JSON.stringify(args["id"])} is not kebab-case: use lowercase words joined by dashes, at most ${MAX_ID} characters`;
  }
  const title = typeof args["title"] === "string" ? args["title"].trim() : "";
  if (title === "") {
    // i18n-ignore: refusal read by the agent
    return "the card has no title: give it one of 1 to 120 characters";
  }
  if (title.length > MAX_TITLE) {
    // i18n-ignore: refusal read by the agent
    return `the title is over ${MAX_TITLE} characters: shorten it and put the rest in the body`;
  }
  if ("body" in args) {
    if (typeof args["body"] !== "string") {
      // i18n-ignore: refusal read by the agent
      return "the body is no string: pass the card's HTML as one string";
    }
    if (args["body"].length > MAX_BODY) {
      // i18n-ignore: refusal read by the agent
      return `the body is over ${MAX_BODY} characters: cut it, and inline no large image`;
    }
  }
  return "actions" in args ? actionsProblem(args["actions"]) : null;
}

/** The card the `card` call `call` shows; null when the rule refuses its arguments (or they still stream). */
export function actionCardOf(args: Args | null, call: string): ActionCard | null {
  if (args === null || actionCardProblem(args) !== null) {
    return null;
  }
  const listed = Array.isArray(args["actions"]) ? (args["actions"] as Args[]) : [];
  const body = args["body"];
  return {
    actions: listed.map((a) => ({
      danger: a["danger"] === true,
      default: a["default"] === true,
      id: String(a["id"]),
      label: String(a["label"]).trim(),
    })),
    ...(typeof body === "string" ? { body } : {}),
    id: typeof args["id"] === "string" ? args["id"] : call,
    title: String(args["title"]).trim(),
  };
}
