/** A model id's provider path (`openrouter/anthropic`) and its own name, for a picker grouped by provider. */
function modelParts(id: string): { readonly provider: string; readonly name: string } {
  const parts = id.split("/");
  const name = parts.pop() ?? id;
  return { name, provider: parts.map((p) => p.replace(/^~/u, "")).join("/") };
}

/** The `:level` suffix of a model selector (`:high`), empty when it has none. Check literal catalog ids first. */
export function levelOf(model: string): string {
  const colon = model.lastIndexOf(":");
  return colon > model.lastIndexOf("/") ? model.slice(colon) : "";
}

export type ModelEfforts = Readonly<Record<string, readonly string[]>>;

/** An unconfirmed model change awaiting a compatible effort or cancellation. */
export type PendingSelection = { readonly model: string | null };

/** Exact catalog ids (including IDs with colons) take precedence over a suffix. */
export function splitModelSelection(
  selector: string,
  listed: readonly string[] | undefined,
): { readonly model: string; readonly effort: string | null } {
  const suffix = listed?.includes(selector) === true ? "" : levelOf(selector);
  return suffix === ""
    ? { model: selector, effort: null }
    : { model: selector.slice(0, -suffix.length), effort: suffix.slice(1) };
}

export function modelSelection(model: string, effort: string | null): string {
  return effort === null ? model : `${model}:${effort}`;
}

/** Validate the chosen identity without parsing it against a possibly different catalog. */
export function isModelPairAvailable(
  model: string,
  effort: string | null,
  listed: readonly string[] | undefined,
  efforts: ModelEfforts | undefined,
): boolean {
  return (
    listed?.includes(model) === true &&
    (effort === null || efforts?.[model]?.includes(effort) === true)
  );
}

export function isModelSelectionAvailable(
  selector: string,
  listed: readonly string[] | undefined,
  efforts: ModelEfforts | undefined,
): boolean {
  const { model, effort } = splitModelSelection(selector, listed);
  return isModelPairAvailable(model, effort, listed, efforts);
}

/** A short version number's part (`4`, `4.5`): the next short number joins it with a dot. */
const VERSION = /^\d{1,2}(?:\.\d{1,2})*$/u;

/** One word of a model's name: a vowelless run of letters is an acronym (`gpt` → `GPT`), else its first letter up. */
function nameWord(part: string): string {
  return /^[a-z]+$/u.test(part) && !/[aeiouy]/u.test(part)
    ? part.toUpperCase()
    : part.charAt(0).toUpperCase() + part.slice(1);
}

/**
 * A model id's name as a person reads it, read off its own last part, its provider path and `:level` left out:
 * `anthropic/claude-haiku-4-5` → `Claude Haiku 4.5`, `openai/gpt-4o-mini` → `GPT 4o Mini`. Derived, not looked up:
 * The agent lists ids only, so a brand's own casing (DeepSeek) reads as `Deepseek`.
 */
export function modelName(id: string): string {
  const base = id.slice(0, id.length - levelOf(id).length);
  const parts: string[] = [];
  for (const part of (base.split("/").at(-1) ?? base).split(/[-_\s]+/u)) {
    const last = parts.at(-1);
    if (part === "") {
      continue;
    }
    if (last !== undefined && VERSION.test(last) && /^\d{1,2}$/u.test(part)) {
      parts[parts.length - 1] = `${last}.${part}`;
    } else {
      parts.push(part);
    }
  }
  return parts.length === 0 ? id : parts.map(nameWord).join(" ");
}

/** A model ID already interpreted as a literal must keep any colon suffix in its label. */
export function catalogModelName(model: string): string {
  return modelName(model) + levelOf(model);
}

/** The models under one provider heading; an empty label draws no heading. */
export type ModelGroup = { readonly label: string; readonly items: readonly string[] };

/**
 * The listed models grouped by provider, in the order the agent lists them, each group's `-latest` aliases first. A first
 * path part every provider shares (`openrouter/`) is left out of the headings, where it tells the groups nothing.
 * `off`, a row's explicit Off, comes first under no heading.
 */
export function groupModels(
  models: readonly string[],
  { off }: { readonly off?: string | undefined } = {},
): ModelGroup[] {
  const groups = new Map<string, string[]>();
  for (const m of models) {
    const { provider } = modelParts(m);
    const items = groups.get(provider);
    if (items === undefined) {
      groups.set(provider, [m]);
    } else {
      items.push(m);
    }
  }
  const providers = [...groups.keys()];
  const shared = providers[0]?.split("/")[0] ?? "";
  const strip =
    providers.length > 1 && shared !== "" && providers.every((p) => p.startsWith(`${shared}/`));
  const latest = (m: string) => Number(m.endsWith("-latest"));
  const listed = [...groups].map(([provider, items]) => ({
    items: items.toSorted((a, b) => latest(b) - latest(a)),
    label: strip ? provider.slice(shared.length + 1) : provider,
  }));
  return off === undefined ? listed : [{ items: [off], label: "" }, ...listed];
}
