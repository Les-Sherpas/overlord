import type { RoleV1 } from "@overlord/api/client/types.gen";
import { splitModelSelection } from "@overlord/core/models";
import { useRoleModel } from "@overlord/core/prompts/roleModel";
import { MainModel } from "@overlord/core/settings/control";
import { word } from "@overlord/core/vocab";
import { useContext, useId } from "react";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { ModelPicker } from "@/components/organisms/ModelPicker";
import { ROW_COLUMNS, ROW_LIST } from "../Row";

export function RoleModel({
  leadSelector,
  project,
  role,
}: {
  readonly leadSelector: string | null;
  readonly project: string;
  readonly role: RoleV1;
}) {
  const { vocab } = useContext(MainModel);
  const main = word(vocab, "main-session");
  const form = useRoleModel(project, role, leadSelector);
  const modelId = useId();
  const isLead = role.role === "lead";
  return (
    <div className="flex flex-col gap-2">
      <div className={`${ROW_LIST} @container px-4 py-3.5`}>
        <div className={`flex flex-col gap-x-4 gap-y-2 @2xl:items-start ${ROW_COLUMNS}`}>
          <span className="font-semibold" id={modelId}>
            Model
          </span>
          <ModelPicker
            attrs={{ "aria-labelledby": modelId }}
            disabled={form.saving}
            efforts={form.efforts}
            effortUnsetLabel={isLead ? "Not set" : "Inherited when supported"}
            fallback={isLead ? "Not set" : `Same as the ${main}`}
            inherited={{ model: form.inheritedModel, onPick: (effort) => form.save(null, effort) }}
            listed={form.listed}
            onPick={(next: string | null) => {
              if (next !== null) {
                const { model, effort } = splitModelSelection(next, form.listed);
                form.save(model, effort);
              }
            }}
            pending={form.pending}
            value={form.model}
            explicitEffort={form.effort}
          />
        </div>
      </div>
      <p className="max-w-measure text-pretty text-muted-foreground text-sm">{form.startsOn}</p>
      {form.modelsError === null ? null : (
        <p className="text-muted-foreground text-sm">Models not read: {form.modelsError}</p>
      )}
      {form.error === null ? null : <ErrorLine muted>Not saved: {form.error}</ErrorLine>}
    </div>
  );
}
