import type { Said } from "../client/types.gen";

/** A waiting fact's `said` for a fixture whose words are written out: each sentence its own template, with no hole. */
export function unsaid(text: string, detail: string) {
  return {
    detail: { params: {}, parts: {}, template: detail },
    text: { params: {}, parts: {}, template: text },
  };
}

/** `template` as overlordd says it: its `{holes}` filled from `params`, its English and its `Said` together. */
export function saying(template: string, params: Record<string, string> = {}) {
  const said: Said = { params, parts: {}, template };
  const english = template.replaceAll(
    /\{(\w+)\}/gu,
    (whole, name: string) => params[name] ?? whole,
  );
  return { english, said };
}

/** A waiting fact of two said sentences, its `text`, `detail` and `said` all agreeing. */
export function waitingOf(
  kind: string,
  text: ReturnType<typeof saying>,
  detail: ReturnType<typeof saying>,
  more: Record<string, unknown> = {},
) {
  return {
    detail: detail.english,
    kind,
    said: { detail: detail.said, text: text.said },
    text: text.english,
    ...more,
  };
}
