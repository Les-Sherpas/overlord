/**
 * Custom properties sharing one comment. Names carry no leading `--`; values are CSS as written. Every token the web
 * app (and, later, another client) reads is data of this shape; `css.ts` renders it.
 */
export type TokenGroup = {
  readonly comment?: string;
  readonly values: Readonly<Record<string, string>>;
};
