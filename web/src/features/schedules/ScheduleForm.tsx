import type { ScheduleRole, UserSchedule } from "@overlord/api/client/types.gen";
import { modelsQuery } from "@overlord/api/models";
import { groupModels, modelName } from "@overlord/core/models";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { formatRun, SCHEDULE_ZONE } from "@overlord/core/schedules/cron";
import { TITLE_MAX } from "@overlord/core/schedules/form";
import { type ScheduleFormState, useScheduleForm } from "@overlord/core/schedules/useScheduleForm";
import { capitalise } from "@overlord/core/text";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { type ReactNode, useId } from "react";
import { Callout } from "@/components/panel/Callout";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Spinner } from "@/components/ui/spinner";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { scheduleFormText } from "./ScheduleForm.i18n";

/** The select's value for "the role's default model". */
const DEFAULT_MODEL = "default";

function Field({
  label,
  htmlFor,
  help,
  children,
}: {
  readonly label: string;
  readonly htmlFor?: string;
  readonly help?: ReactNode;
  readonly children: ReactNode;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <label className="font-mono text-foreground text-xs" htmlFor={htmlFor}>
        {label}
      </label>
      {children}
      {help === undefined ? null : <p className="text-muted-foreground text-2xs">{help}</p>}
    </div>
  );
}

/** The two roles as bordered rows of one radio group, each with what it does. */
function RoleField({
  roles,
  value,
  onChange,
}: {
  readonly roles: readonly ScheduleRole[];
  readonly value: string;
  readonly onChange: (role: ScheduleRole) => void;
}) {
  const name = useId();
  return (
    <fieldset className="flex flex-col gap-1.5">
      <legend className="mb-1.5 font-mono text-foreground text-xs">
        {scheduleFormText("role")}
      </legend>
      {roles.map((role) => (
        <label
          className={cn(
            "flex cursor-pointer items-start gap-2.5 rounded-lg border border-border bg-card px-3 py-2 text-sm hover:border-border-strong pointer-coarse:min-h-11",
            "has-checked:border-accent-border has-checked:bg-accent",
            "has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-solid has-focus-visible:outline-ring",
          )}
          key={role.id}
        >
          <input
            checked={value === role.id}
            className="mt-1 accent-primary"
            name={name}
            onChange={() => onChange(role)}
            type="radio"
            value={role.id}
          />
          <span className="flex min-w-0 flex-col gap-0.5">
            <span className="font-mono">{role.label}</span>
            <span className="text-muted-foreground text-xs">{role.about}</span>
          </span>
        </label>
      ))}
    </fieldset>
  );
}

function ModelField({
  id,
  value,
  fallback,
  onChange,
}: {
  readonly id: string;
  readonly value: string | null;
  /** The role's default model, said in the first choice. */
  readonly fallback: string;
  readonly onChange: (model: string | null) => void;
}) {
  const models = useQuery(modelsQuery);
  const listed = models.data?.models ?? [];
  const groups = groupModels(
    value === null || listed.includes(value) ? listed : [value, ...listed],
  );
  const first = scheduleFormText("defaultModel", { model: fallback });
  const items = [
    { label: first, value: DEFAULT_MODEL },
    ...groups.flatMap((g) => g.items.map((m) => ({ label: modelName(m), value: m }))),
  ];
  return (
    <Select
      items={items}
      onValueChange={(next) => {
        if (typeof next === "string") {
          onChange(next === DEFAULT_MODEL ? null : next);
        }
      }}
      value={value ?? DEFAULT_MODEL}
    >
      <SelectTrigger className="w-full font-mono text-xs" id={id}>
        <SelectValue className="min-w-0 truncate" />
      </SelectTrigger>
      <SelectContent>
        <SelectGroup>
          <SelectItem value={DEFAULT_MODEL}>{first}</SelectItem>
        </SelectGroup>
        {groups.map((group) => (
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
  );
}

/** What overlordd read the When text as: the sentence, the cron, the next five fire times on the schedule's clock. */
function PreviewCard({ form, id }: { readonly form: ScheduleFormState; readonly id: string }) {
  const now = useNowEvery(AGE_STEP_MS);
  const { preview, stale } = form;
  if (preview === null) {
    return (
      <p className="text-muted-foreground text-xs" id={id}>
        {scheduleFormText("hint")}
      </p>
    );
  }
  const { explain } = preview;
  return (
    <section
      aria-label={scheduleFormText("meaning")}
      className={cn(
        "flex flex-col gap-2 rounded-lg border bg-muted/40 p-3 transition-opacity",
        stale && "opacity-60",
      )}
      id={id}
    >
      {stale ? <p className="font-medium text-xs">{scheduleFormText("changed")}</p> : null}
      <p
        aria-live="polite"
        className="font-medium text-sm [overflow-wrap:break-word]"
        role="status"
      >
        {capitalise(explain.words)}
      </p>
      <p className="font-mono text-muted-foreground text-xs">{explain.schedule}</p>
      <h3 className="font-medium text-muted-foreground text-xs">
        {scheduleFormText("nextRuns", { zone: SCHEDULE_ZONE })}
      </h3>
      <ol className="gap-x-6 text-sm tabular-nums">
        {explain.next.map((iso) => (
          <li key={iso}>{capitalise(formatRun(Date.parse(iso), now))}</li>
        ))}
      </ol>
    </section>
  );
}

/**
 * The Add / Edit form, the body of the schedule's dock tab: its fields scroll, its footer (Cancel, Save) stays in
 * reach. The When text is read by overlordd on Explain (and Enter in the field), and Save stays off until the preview
 * reads the text as it stands. ⌘/Ctrl+Enter saves.
 */
export function ScheduleForm({
  project,
  schedule,
  roles,
  onSaved,
  onCancel,
}: {
  readonly project: string;
  /** The schedule being edited; null for a new one. */
  readonly schedule: UserSchedule | null;
  readonly roles: readonly ScheduleRole[];
  readonly onSaved: (saved: UserSchedule) => void;
  readonly onCancel: () => void;
}) {
  const form = useScheduleForm({ onSaved, project, schedule });
  const ids = {
    enabled: useId(),
    error: useId(),
    model: useId(),
    prompt: useId(),
    title: useId(),
    when: useId(),
  };
  const hint = useId();
  const { draft } = form;
  const role = roles.find((r) => r.id === draft.profile);
  return (
    <form
      className="flex min-h-0 flex-1 flex-col"
      noValidate
      onKeyDown={(event) => {
        if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
          event.preventDefault();
          form.save();
        }
      }}
      onSubmit={(event) => {
        event.preventDefault();
        form.save();
      }}
    >
      <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4 text-sm">
        <Field htmlFor={ids.title} label={scheduleFormText("title")}>
          <Input
            autoComplete="off"
            id={ids.title}
            maxLength={TITLE_MAX}
            onChange={(event) => form.set({ title: event.target.value })}
            required
            value={draft.title}
          />
        </Field>
        <RoleField
          onChange={(next) => form.set({ profile: next.id })}
          roles={roles}
          value={draft.profile}
        />
        <Field htmlFor={ids.model} label={scheduleFormText("model")}>
          <ModelField
            fallback={role?.default_model ?? scheduleFormText("roleDefault")}
            id={ids.model}
            onChange={(model) => form.set({ model })}
            value={draft.model}
          />
        </Field>
        <Field htmlFor={ids.when} label={scheduleFormText("when")}>
          <div className="flex items-start gap-2">
            <Input
              aria-describedby={form.explainError === null ? hint : `${hint} ${ids.error}`}
              aria-invalid={form.explainError !== null}
              autoComplete="off"
              id={ids.when}
              onChange={(event) => form.set({ when: event.target.value })}
              onKeyDown={(event) => {
                if (event.key === "Enter" && !event.metaKey && !event.ctrlKey) {
                  event.preventDefault();
                  form.explain();
                }
              }}
              placeholder={scheduleFormText("whenPlaceholder")}
              value={draft.when}
            />
            <Button
              disabled={draft.when.trim() === "" || form.explaining}
              onClick={form.explain}
              type="button"
              variant="outline"
            >
              {form.explaining ? <Spinner aria-label={scheduleFormText("reading")} /> : null}
              {form.explaining ? scheduleFormText("readingNow") : scheduleFormText("explain")}
            </Button>
          </div>
          {form.explainError === null ? null : (
            <p className="text-destructive text-xs" id={ids.error} role="alert">
              {form.explainError}
            </p>
          )}
          <PreviewCard form={form} id={hint} />
        </Field>
        <Field
          htmlFor={ids.prompt}
          label={scheduleFormText("prompt")}
          help={scheduleFormText("promptHelp")}
        >
          <Textarea
            className="min-h-24 font-mono text-xs"
            id={ids.prompt}
            onChange={(event) => form.set({ prompt: event.target.value })}
            required
            value={draft.prompt}
          />
        </Field>
        <div className="flex items-center gap-2 font-mono text-xs">
          <Switch
            checked={draft.enabled}
            className="focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-solid focus-visible:outline-ring focus-visible:ring-0"
            id={ids.enabled}
            onCheckedChange={(enabled) => form.set({ enabled })}
          />
          <label htmlFor={ids.enabled}>{scheduleFormText("startEnabled")}</label>
        </div>
      </div>
      <div className="flex shrink-0 flex-col gap-2 border-t border-border-faint bg-sidebar px-4 py-3">
        {form.saveError === null ? null : (
          <Callout title={scheduleFormText("notSaved")} tone="fault">
            {form.saveError}
          </Callout>
        )}
        {form.blocker === null ? null : (
          <p className="text-muted-foreground text-xs">{form.blocker}</p>
        )}
        <div className="flex justify-end gap-2">
          <Button onClick={onCancel} type="button" variant="outline">
            {scheduleFormText("cancel")}
          </Button>
          <Button disabled={form.blocker !== null || form.saving} type="submit">
            {form.saving ? scheduleFormText("saving") : scheduleFormText("save")}
          </Button>
        </div>
      </div>
    </form>
  );
}
