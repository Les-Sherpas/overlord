export type Rule =
  | "colour"
  | "emoji"
  | "font"
  | "form"
  | "gradient"
  | "overflow"
  | "theme"
  | "whiteboard";
export type Finding = { readonly rule: Rule; readonly detail: string };

/** The rules that read the page's text; `overflow` needs a browser. */
export const STATIC_RULES: readonly Rule[] = [
  "colour",
  "emoji",
  "font",
  "form",
  "gradient",
  "theme",
  "whiteboard",
];
export const RULES: readonly Rule[] = [...STATIC_RULES, "overflow"];
