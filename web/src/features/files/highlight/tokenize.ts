import type { Lang } from "@overlord/core/files/highlight/languages";
import {
  BLOCK,
  COLOURS,
  type HighlightCancel,
  type HighlightReply,
  type HighlightRequest,
  linesOf,
  type TokenLine,
} from "@overlord/core/files/highlight/protocol";
import {
  createCssVariablesTheme,
  createHighlighterCore,
  type GrammarState,
  type HighlighterCore,
} from "shiki/core";
import { createJavaScriptRegexEngine } from "shiki/engine/javascript";
import { GRAMMARS } from "./grammars";

const THEME = createCssVariablesTheme({ name: "panel", variablePrefix: "--hl-" });
/** Lines longer than this come back uncoloured, so one minified line cannot stall the rest. */
const MAX_LINE = 5000;

let highlighter: Promise<HighlighterCore> | null = null;
const loaded = new Set<Lang>();

/** The worker's one highlighter, with `lang`'s grammar loaded. */
async function ready(lang: Lang): Promise<HighlighterCore> {
  highlighter ??= createHighlighterCore({
    engine: createJavaScriptRegexEngine(),
    langs: [],
    themes: [THEME],
  });
  const hl = await highlighter;
  if (!loaded.has(lang)) {
    await hl.loadLanguage((await GRAMMARS[lang]()).default);
    loaded.add(lang);
  }
  return hl;
}

/** A Shiki colour (`var(--hl-token-keyword)`) as its index in `COLOURS`; anything else is the foreground. */
function colourOf(color: string | undefined): number {
  const name = color?.slice("var(--hl-".length, -1);
  const index = COLOURS.findIndex((known) => known === name);
  return Math.max(index, 0);
}

/**
 * `text` (as `linesOf` splits it) in blocks of `BLOCK` lines, each line its tokens, the grammar's state carried from
 * one block to the next. Adjacent tokens of one colour are merged.
 */
export function* blocksOf(
  hl: HighlighterCore,
  text: string,
  lang: Lang,
): Generator<TokenLine[], void, undefined> {
  const lines = linesOf(text);
  let grammarState: GrammarState | undefined;
  for (let start = 0; start < lines.length; start += BLOCK) {
    const themed = hl.codeToTokensBase(lines.slice(start, start + BLOCK).join("\n"), {
      // `exactOptionalPropertyTypes`: no state yet is no key, never `grammarState: undefined`.
      ...(grammarState === undefined ? {} : { grammarState }),
      lang,
      theme: "panel",
      tokenizeMaxLineLength: MAX_LINE,
    });
    grammarState = hl.getLastGrammarState(themed);
    yield themed.map((line) => {
      const merged: [string, number][] = [];
      for (const token of line) {
        const colour = colourOf(token.color);
        const last = merged.at(-1);
        if (last !== undefined && last[1] === colour) {
          last[0] += token.content;
        } else {
          merged.push([token.content, colour]);
        }
      }
      return merged;
    });
  }
}

/**
 * The worker's message handler: a request is answered block by block through `post`, yielding to the event loop
 * between blocks so that a cancel, or a newer request under the same id, stops it.
 */
export function serve(
  post: (reply: HighlightReply) => void,
): (message: HighlightRequest | HighlightCancel) => Promise<void> {
  const live = new Map<number, symbol>();
  return async (message) => {
    if ("cancel" in message) {
      live.delete(message.id);
      return;
    }
    const { id, lang, text } = message;
    const mine = Symbol(id);
    live.set(id, mine);
    try {
      const hl = await ready(lang);
      const count = Math.ceil(linesOf(text).length / BLOCK);
      let index = 0;
      for (const lines of blocksOf(hl, text, lang)) {
        if (live.get(id) !== mine) {
          return;
        }
        post({ id, index, last: index === count - 1, lines });
        index += 1;
        // The executor form: `web/`'s lib (ES2023) predates `Promise.withResolvers`.
        await new Promise((resume) => setTimeout(resume, 0));
      }
    } catch (error) {
      if (live.get(id) === mine) {
        post({ failed: String(error), id });
      }
    } finally {
      if (live.get(id) === mine) {
        live.delete(id);
      }
    }
  };
}
