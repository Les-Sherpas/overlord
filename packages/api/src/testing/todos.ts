import type { TodoCounts, TodoSummary, Todos, TodosPage } from "@overlord/api/client/types.gen";

/** A todo as the panel read writes it: the server's row, its band and its unseen dot included. */
type TodoFixture = Todos[number];

const LEVELS: readonly string[] = ["CRITICAL", "HIGH", "MEDIUM", "LOW", "NONE"];
const BANDS: readonly string[] = ["needs", "hand", "later", "closed"];
const AGES: readonly string[] = ["today", "week", "month", "older"];
/** The fixtures' clock, in the wire's epoch seconds: the server's `now` for the age steps. */
const NOW_S = 1_800_000_020;
const DAY_S = 86_400;

/** The Age filter's step for a todo, as the server reads it: from the cited message's time, else the todo's. */
function ageOf(todo: TodoFixture): string {
  const age = NOW_S - (todo.cited_ts ?? todo.created_ts);
  if (age <= DAY_S) {
    return "today";
  }
  if (age <= 7 * DAY_S) {
    return "week";
  }
  return age <= 30 * DAY_S ? "month" : "older";
}

/** The channels a todo rests on: its citations' channels, or its own channel when it cites none. */
function channelsOf(todo: TodoFixture): string[] {
  return todo.sources.length === 0
    ? [todo.channel]
    : [...new Set(todo.sources.map((s) => s.channel))];
}

/** A comma list in the query, empty parts dropped. */
function list(query: Readonly<Record<string, string>>, name: string): string[] {
  return (query[name] ?? "")
    .split(",")
    .map((value) => value.trim())
    .filter((value) => value !== "");
}

/** The rows a dimension's own filter leaves, every other filter kept: what its menu counts. */
function faceted(
  todos: readonly TodoFixture[],
  query: Readonly<Record<string, string>>,
): (skip: string) => TodoFixture[] {
  const bands = list(query, "band");
  const ages = list(query, "age");
  const sources = list(query, "source");
  const levels = list(query, "level");
  const states = list(query, "state");
  const committed = list(query, "commitment");
  const q = (query.q ?? "").toLowerCase();
  return (skip) =>
    todos.filter(
      (todo) =>
        (skip === "band" || bands.length === 0 || bands.includes(todo.band)) &&
        (skip === "age" || ages.length === 0 || ages.includes(ageOf(todo))) &&
        (skip === "source" ||
          sources.length === 0 ||
          channelsOf(todo).some((channel) => sources.includes(channel))) &&
        (skip === "level" || levels.length === 0 || levels.includes(todo.level)) &&
        (skip === "state" || states.length === 0 || states.includes(todo.state)) &&
        (skip === "commitment" ||
          committed.length === 0 ||
          committed.includes(todo.commitment ?? "no")) &&
        (q === "" ||
          [todo.id, todo.title, todo.text, todo.source, ...todo.sources.map((s) => s.sender ?? "")]
            .join(" ")
            .toLowerCase()
            .includes(q)),
    );
}

function tally(todos: readonly TodoFixture[], values: (todo: TodoFixture) => string[]) {
  const counts: Record<string, number> = {};
  for (const todo of todos) {
    for (const value of values(todo)) {
      counts[value] = (counts[value] ?? 0) + 1;
    }
  }
  return counts;
}

/** The server's counts for a request: each dimension over the rows every other filter leaves. */
export function todosCounts(todos: readonly TodoFixture[], query = {}): TodoCounts {
  const leaving = faceted(todos, query);
  const band = Object.fromEntries(BANDS.map((one) => [one, 0])) as Record<string, number>;
  for (const [one, n] of Object.entries(tally(leaving("band"), (t) => [t.band]))) {
    band[one] = n;
  }
  const age = Object.fromEntries(AGES.map((one) => [one, 0])) as Record<string, number>;
  for (const [one, n] of Object.entries(tally(leaving("age"), (t) => [ageOf(t)]))) {
    age[one] = n;
  }
  return {
    age,
    band,
    commitment: tally(leaving("commitment"), (t) => [t.commitment ?? "no"]),
    level: tally(leaving("level"), (t) => [t.level]),
    source: tally(leaving("source"), channelsOf),
    state: tally(leaving("state"), (t) => [t.state]),
  };
}

/** The server's badge counts, unfiltered: every band's total and the unseen todos in Needs you. */
function todosSummary(todos: readonly TodoFixture[]): TodoSummary {
  const band = Object.fromEntries(BANDS.map((one) => [one, 0])) as Record<string, number>;
  for (const [one, n] of Object.entries(tally(todos, (t) => [t.band]))) {
    band[one] = n;
  }
  return {
    bands: band,
    unseen_needs: todos.filter((t) => t.unseen && t.band === "needs").length,
  };
}

/** One sort key's value, as the server orders by it. */
function sortValue(todo: TodoFixture, key: string): string | number {
  switch (key) {
    case "level":
      return LEVELS.indexOf(todo.level);
    case "age":
      // Age is from the cited message's time, else the todo's own, as the server reads it: ascending is newer.
      return -(todo.cited_ts ?? todo.created_ts);
    default:
      return String((todo as unknown as Record<string, unknown>)[key] ?? "");
  }
}

/**
 * What `GET /api/todos` answers for `todos` under `query`: the double the page's tests run against. It pages by
 * `offset` and `limit`, filters and sorts as the server does, and counts each menu as the server does — enough for the
 * page's own tests, never a second copy of the band (the fixture's rows carry theirs).
 */
export function todosPage(
  todos: readonly TodoFixture[],
  query: Readonly<Record<string, string>> = {},
): TodosPage {
  const leaving = faceted(todos, query);
  let rows = leaving("");
  const keys = (query.sort ?? "level,-age")
    .split(",")
    .filter((key) => key !== "")
    .map((key) => ({ desc: key.startsWith("-"), id: key.replace(/^-/, "") }));
  // The server's first key: an open todo committed to with a deadline, the soonest due first.
  const due = (todo: TodoFixture) =>
    todo.band !== "closed" && todo.commitment !== null && todo.due_ts !== null
      ? todo.due_ts
      : Number.POSITIVE_INFINITY;
  rows = [...rows].sort((a, b) => {
    if (due(a) !== due(b)) {
      return due(a) < due(b) ? -1 : 1;
    }
    for (const key of keys) {
      const left = sortValue(a, key.id);
      const right = sortValue(b, key.id);
      if (left !== right) {
        return (left < right ? -1 : 1) * (key.desc ? -1 : 1);
      }
    }
    return a.id < b.id ? -1 : 1;
  });
  const limit = Number(query.limit ?? 50);
  const at = Number(query.offset ?? 0);
  return {
    counts: todosCounts(todos, query),
    items: rows.slice(at, at + limit),
    next_cursor: null,
    summary: todosSummary(todos),
    total: rows.length,
  };
}
