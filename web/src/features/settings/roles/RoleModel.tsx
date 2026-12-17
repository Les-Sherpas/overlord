/**
 * A role's Model tab: the model and the effort a new session of the role starts on, each a picker written at once,
 * then one line saying what that is and that a live session keeps its own.
 */
import type { RoleV1 } from "@overlord/api/client/types.gen";
import { modelName } from "@overlord/core/models";
import { EFFORTS, SAME, useRoleModel } from "@overlord/core/prompts/roleModel";
import { MainModel } from "@overlord/core/settings/control";
import { word } from "@overlord/core/vocab";
import { type ReactNode, useContext, useId } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { ROW_LIST } from "../Row";
import { roleModelText } from "./RoleModel.i18n";

/** One picker's row, laid out as the settings rows are: its name, and its control in the fixed column beside it. */
function PickerRow({
  label,
  labelId,
  children,
}: {
  readonly label: string;
  readonly labelId: string;
  readonly children: ReactNode;
}) {
  return (
    <li className="@container px-4 py-3.5">
      <div className="flex flex-col gap-x-4 gap-y-2 @2xl:grid @2xl:grid-cols-[minmax(0,1fr)_20rem] @2xl:items-center @2xl:gap-x-6">
        <span className="font-semibold" id={labelId}>
          {label}
        </span>
        {children}
      </div>
    </li>
  );
}

export function RoleModel({ project, role }: { readonly project: string; readonly role: RoleV1 }) {
  const { vocab } = useContext(MainModel);
  const form = useRoleModel({ main: word(vocab, "main-session"), project, role });
  const modelId = useId();
  const effortId = useId();
  const modelItems = [
    { label: form.sameModel, value: SAME },
    ...form.groups.flatMap((g) => g.items.map((m) => ({ label: modelName(m), value: m }))),
  ];
  const effortItems = [
    { label: form.sameEffort, value: SAME },
    ...EFFORTS.map((e) => ({ label: e, value: e })),
  ];
  return (
    <div className="flex flex-col gap-2">
      <ul className={ROW_LIST}>
        <PickerRow label={roleModelText("model")} labelId={modelId}>
          <Select
            items={modelItems}
            onValueChange={(next) => {
              if (typeof next === "string" && next !== form.model) {
                form.pickModel(next);
              }
            }}
            value={form.model}
          >
            <SelectTrigger aria-labelledby={modelId} className="w-full" disabled={form.saving}>
              <SelectValue className="min-w-0 truncate" />
            </SelectTrigger>
            <SelectContent>
              <SelectGroup>
                <SelectItem value={SAME}>{form.sameModel}</SelectItem>
              </SelectGroup>
              {form.groups.map((group) => (
                <SelectGroup key={group.label}>
                  {group.label === "" ? null : <SelectLabel>{group.label}</SelectLabel>}
                  {group.items.map((m) => (
                    <SelectItem key={m} value={m}>
                      <span>{modelName(m)}</span>
                      <span className="font-mono text-muted-foreground text-xs">{m}</span>
                    </SelectItem>
                  ))}
                </SelectGroup>
              ))}
            </SelectContent>
          </Select>
        </PickerRow>
        <PickerRow label={roleModelText("effort")} labelId={effortId}>
          <Select
            items={effortItems}
            onValueChange={(next) => {
              if (typeof next === "string" && next !== form.effort) {
                form.pickEffort(next);
              }
            }}
            value={form.effort}
          >
            <SelectTrigger aria-labelledby={effortId} className="w-full" disabled={form.saving}>
              <SelectValue className="min-w-0 truncate" />
            </SelectTrigger>
            <SelectContent>
              {effortItems.map((e) => (
                <SelectItem key={e.value} value={e.value}>
                  {e.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </PickerRow>
      </ul>
      <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">{form.startsOn}</p>
      {form.modelsError === null ? null : (
        <p className="text-muted-foreground text-sm">
          {roleModelText("modelsNotRead", { error: form.modelsError })}
        </p>
      )}
      {form.error === null ? null : (
        <ErrorLine muted>{roleModelText("notSaved", { error: form.error })}</ErrorLine>
      )}
    </div>
  );
}
