import type { Lang } from "./languages";

/** The CSS-variables theme's colours, as Shiki names them after `--hl-`; a token carries its index. */
export const COLOURS = [
  "foreground",
  "token-constant",
  "token-string",
  "token-comment",
  "token-keyword",
  "token-parameter",
  "token-function",
  "token-string-expression",
  "token-punctuation",
  "token-link",
] as const;

/** A run of text in one colour: its text and its index in `COLOURS`. */
export type Token = readonly [text: string, colour: number];
export type TokenLine = readonly Token[];
/** Each block's lines as the worker posted them; a block not yet arrived is undefined. */
export type TokenBlocks = readonly (readonly TokenLine[] | undefined)[];

/** Lines per block: the worker posts one block at a time, and `NumberedLines` renders and memoises per block. */
export const BLOCK = 500;

export type HighlightRequest = { readonly id: number; readonly text: string; readonly lang: Lang };
export type HighlightCancel = { readonly id: number; readonly cancel: true };
/** Block `index` of request `id`, `last` on its final block; `failed` when the grammar or a block threw. */
export type HighlightReply =
  | {
      readonly id: number;
      readonly index: number;
      readonly lines: readonly TokenLine[];
      readonly last: boolean;
    }
  | { readonly id: number; readonly failed: string };

/** `text`'s lines, a final newline ending the last one rather than opening another. */
export function linesOf(text: string): string[] {
  return (text.endsWith("\n") ? text.slice(0, -1) : text).split("\n");
}
