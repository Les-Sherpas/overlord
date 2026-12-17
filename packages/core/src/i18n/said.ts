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
