/**
 * A sentence overlordd wrote for the panel and kept as its English template and parameters (`Said`,
 * `crates/overlord/src/swarm/said.rs`), said in the panel's language: a French panel takes the French of the
 * template from `SAID_SHAPES_FR`. A sentence with no French (a shape added without one) reads as overlordd wrote it,
 * never as a key or a blank. A part (`{waits}`, `{more}`) is said by its own template and joined by `, `.
 */
import type { Said, SaidPart } from "@overlord/api/client/types.gen";
import { NO_VOCAB } from "@overlord/api/vocab";
import { currentLanguage } from "./language";
import { format, type Params } from "./messages";
import { SAID_SHAPES_FR } from "./saidShapes.fr";
import { termParams } from "./serverText";

/** Words overlordd puts in a hole when it has no name for it: their French, whatever sentence they sit in. */
const FIXED_WORDS_FR: Readonly<Record<string, string>> = {
  "a reviewer": "un relecteur",
  "its session": "sa session",
  "its train": "son train",
  between: "en attente",
  gone: "partie",
  idle: "inactive",
  none: "aucun",
  working: "au travail",
};

function partText(part: SaidPart, params: Params): string {
  const french = SAID_SHAPES_FR[part.template];
  return french === undefined
    ? format(part.template, part.params)
    : format(french, { ...params, ...frenchParams(part.params) });
}

function frenchParams(params: Readonly<Record<string, string>>): Params {
  return Object.fromEntries(
    Object.entries(params).map(([name, value]) => [name, FIXED_WORDS_FR[value] ?? value]),
  );
}

/** `said` in the panel's language; `english` (the text overlordd also wrote) when the panel is English or the shape has no French. */
export function saidText(said: Said, english: string): string {
  const french = currentLanguage() === "fr" ? SAID_SHAPES_FR[said.template] : undefined;
  if (french === undefined) {
    return english;
  }
  const terms = termParams(NO_VOCAB);
  const parts = Object.fromEntries(
    Object.entries(said.parts).map(([name, list]) => [
      name,
      list.map((part) => partText(part, terms)).join(", "),
    ]),
  );
  return format(french, { ...terms, ...frenchParams(said.params), ...parts });
}

/** A shape's English template as a pattern that reads its holes back out of the English it wrote. */
function shapePattern(template: string): RegExp {
  const seen = new Set<string>();
  const pieces = template.split(/(\{\w+\})/u).map((piece) => {
    if (!/^\{\w+\}$/u.test(piece)) {
      return piece.replaceAll(/[.*+?^${}()|[\]\\]/gu, "\\$&");
    }
    const name = piece.slice(1, -1);
    // A hole said twice (`Ask {session} …{session}`) holds the same words both times.
    const pattern = seen.has(name) ? `\\k<${name}>` : `(?<${name}>.*?)`;
    seen.add(name);
    return pattern;
  });
  return new RegExp(`^${pieces.join("")}$`, "u");
}

const SHAPES = Object.keys(SAID_SHAPES_FR).map((template) => ({
  pattern: shapePattern(template),
  template,
}));

/**
 * `english`, a fact overlordd stored as English text (a ticket alert's detail), in the panel's language: read back
 * through the shape that wrote it, the first whose holes fit. Text no shape fits reads as stored.
 */
export function storedSaidText(english: string): string {
  if (currentLanguage() !== "fr") {
    return english;
  }
  for (const { pattern, template } of SHAPES) {
    const params = english.match(pattern)?.groups;
    if (params !== undefined) {
      return saidText({ params: { ...params }, parts: {}, template }, english);
    }
  }
  return english;
}
