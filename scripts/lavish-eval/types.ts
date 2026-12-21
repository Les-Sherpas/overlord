export type Rule =
  | "cdn"
  | "colour"
  | "emoji"
  | "font"
  | "form"
  | "gradient"
  | "overflow"
  | "size"
  | "theme"
  | "whiteboard";
export type Finding = { readonly rule: Rule; readonly detail: string };

/** The rules that read the page's text; `overflow` needs a browser. */
export const STATIC_RULES: readonly Rule[] = [
  "cdn",
  "colour",
  "emoji",
  "font",
  "form",
  "gradient",
  "size",
  "theme",
  "whiteboard",
];
export const RULES: readonly Rule[] = [...STATIC_RULES, "overflow"];
