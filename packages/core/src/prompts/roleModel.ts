/**
 * A role's Model tab: its model and effort pickers and what a new session of the role starts on. A pick writes at once
 * (`PUT /api/roles/{role}/model`); either picker's first choice follows the main session's (for the main session itself:
 * none set). A change reaches the sessions started after it, never a live one.
 */
import type { EffortV1, RoleV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { modelsQuery } from "@overlord/api/models";
import { useRoleModelWrite } from "@overlord/api/prompts/roles";
import { useQuery } from "@tanstack/react-query";
import { groupModels, levelOf, type ModelGroup, modelName } from "../models";

const PERSISTENT = "persistent";

/** The legacy role effort choices. Newer values are offered only when the model advertises them. */
const EFFORTS: readonly EffortV1[] = [
  "off",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
  "auto",
];

/** What either picker holds while the role follows the main session's: no model id or level is spelled so. */
export const SAME = "same";

/** A `provider/id:effort` selector split into its model id and its level (empty when it names none). */
function splitSelector(selector: string): { readonly model: string; readonly effort: string } {
  const level = levelOf(selector);
  return { effort: level.slice(1), model: selector.slice(0, selector.length - level.length) };
}

/** The two pickers' choices and the line under them, for one role. */
export type RoleModelView = {
  /** The model picker's value: a model id, or `SAME`. */
  readonly model: string;
  /** What the model picker's `SAME` choice says. */
  readonly sameModel: string;
  /** The catalog's models by provider, the role's own first under no heading when the catalog does not list it. */
  readonly groups: readonly ModelGroup[];
  /** The effort picker's value: a level, or `SAME`. */
  readonly effort: string;
  /** What the effort picker's `SAME` choice says. */
  readonly sameEffort: string;
  /** What a new session of the role starts on, and that a live one keeps its own: one sentence. */
  readonly startsOn: string;
};

/**
 * The view of `role`'s model and effort: `listed` the catalog's models, `main` the workspace's word for the main
 * session, whose role's own `SAME` choices say none is set.
 */
export function roleModelView({
  role,
  listed,
  main,
}: {
  readonly role: RoleV1;
  readonly listed: readonly string[];
  readonly main: string;
}): RoleModelView {
  const own = role.model;
  // What the main session's are is said by `startsOn` under the pickers, so the choice stays short enough to read whole.
  const same = role.role === "lead" ? "Not set" : `Same as the ${main}`;
  const unlisted = own.model !== null && !listed.includes(own.model);
  const groups = groupModels(listed);
  const starts =
    own.startsOnModel == null
      ? splitSelector(own.startsOn ?? "")
      : { effort: own.startsOnEffort ?? "", model: own.startsOnModel };
  const on =
    starts.model === ""
      ? "the agent's default model"
      : `${modelName(starts.model)}${starts.effort === "" ? "" : ` at ${starts.effort} effort`}`;
  return {
    effort: own.effort ?? own.configuredEffort ?? SAME,
    groups:
      unlisted && own.model !== null ? [{ items: [own.model], label: "" }, ...groups] : groups,
    model: own.model ?? SAME,
    sameEffort: same,
    sameModel: same,
    startsOn: `A new ${role.word} starts on ${on}; a live one keeps the model it runs.`,
  };
}

/**
 * `role`'s Model tab: its view (`roleModelView`), the catalog read, and the two picks, each written at once with the
 * other picker's stored value. `saving` while a write is in flight; `error` a refused or failed write, null otherwise.
 */
export function useRoleModel({
  project,
  role,
  main,
}: {
  readonly project: string;
  readonly role: RoleV1;
  readonly main: string;
}) {
  const models = useQuery(modelsQuery);
  const write = useRoleModelWrite(project);
  // While a pick is written, the pickers show it rather than the value it replaces.
  const pending = write.isPending ? write.variables : undefined;
  const shown =
    pending === undefined
      ? role
      : {
          ...role,
          model: {
            ...role.model,
            configuredEffort: pending.configuredEffort ?? null,
            effort: pending.effort,
            model: pending.model,
          },
        };
  const view = roleModelView({ listed: models.data?.models ?? [], main, role: shown });
  const stored = shown.model;
  const save = (model: string | null, effort: EffortV1 | null, configuredEffort?: string | null) =>
    write.mutate({
      ...(configuredEffort == null ? {} : { configuredEffort }),
      effort,
      model,
      role: role.role,
    });
  const effective = stored.model ?? stored.startsOnModel;
  const allowPersistent =
    view.effort === PERSISTENT ||
    (effective != null && models.data?.thinking?.[effective]?.includes(PERSISTENT) === true);
  return {
    ...view,
    efforts: allowPersistent ? [...EFFORTS, PERSISTENT] : EFFORTS,
    error: write.isError ? messageOf(write.error) : null,
    modelsError: models.isError ? messageOf(models.error) : null,
    pickEffort: (next: string) => {
      if (next === PERSISTENT && allowPersistent) {
        save(stored.model, null, PERSISTENT);
      } else {
        save(stored.model, EFFORTS.find((effort) => effort === next) ?? null);
      }
    },
    pickModel: (next: string) =>
      save(next === SAME ? null : next, stored.effort, stored.configuredEffort),
    saving: write.isPending,
  };
}
