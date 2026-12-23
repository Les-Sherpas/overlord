import type { ScheduleRole, UserSchedule } from "@overlord/api/client/types.gen";
import { modelsQuery } from "@overlord/api/models";
import { splitModelSelection } from "@overlord/core/models";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { formatRun, SCHEDULE_ZONE } from "@overlord/core/schedules/cron";
import { TITLE_MAX } from "@overlord/core/schedules/form";
import {
  type ScheduleEditor,
  type ScheduleFormState,
  useScheduleForm,
} from "@overlord/core/schedules/useScheduleForm";
import { capitalise } from "@overlord/core/text";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { createContext, use, useId } from "react";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import { Spinner } from "@/components/atoms/Spinner";
import { Switch } from "@/components/atoms/Switch";
import { Textarea } from "@/components/atoms/Textarea";
import { Callout } from "@/components/molecules/Callout";
import { Field } from "@/components/molecules/Field";
import { ModelPicker } from "@/components/organisms/ModelPicker";

/** The open dock item keeps the editor; standalone forms own their editor locally. */
export const ScheduleEditorContext = createContext<ScheduleEditor | undefined>(undefined);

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
      <legend className="mb-1.5 font-mono text-foreground text-xs">Role</legend>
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

/** What overlordd read the When text as: the sentence, the cron, the next five fire times on the schedule's clock. */
function PreviewCard({ form, id }: { readonly form: ScheduleFormState; readonly id: string }) {
  const now = useNowEvery(AGE_STEP_MS);
  const { preview, stale } = form;
  if (preview === null) {
    return (
      <p className="text-muted-foreground text-xs" id={id}>
        Say it in words or as a crontab, then Explain: you see when it runs before you save.
      </p>
    );
  }
  const { explain } = preview;
  return (
    <section
      aria-label="What it means"
      className={cn(
        "flex flex-col gap-2 rounded-lg border bg-muted/40 p-3 transition-opacity",
        stale && "opacity-60",
      )}
      id={id}
    >
      {stale ? <p className="font-medium text-xs">Changed — explain again.</p> : null}
      <p
        aria-live="polite"
        className="font-medium text-sm [overflow-wrap:break-word]"
        role="status"
      >
        {capitalise(explain.words)}
      </p>
      <p className="font-mono text-muted-foreground text-xs">{explain.schedule}</p>
      <h3 className="font-medium text-muted-foreground text-xs">Next runs · {SCHEDULE_ZONE}</h3>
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
  const editor = use(ScheduleEditorContext);
  const models = useQuery(modelsQuery);
  const form = useScheduleForm({ editor, models: models.data, onSaved, project, schedule });
  const enabledId = useId();
  const hint = useId();
  const { draft } = form;
  const selection =
    typeof draft.model === "string"
      ? splitModelSelection(draft.model, models.data?.models)
      : { effort: draft.model?.thinking ?? null, model: draft.model?.model ?? null };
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
        <Field label="Title">
          {(attrs) => (
            <Input
              {...attrs}
              autoComplete="off"
              maxLength={TITLE_MAX}
              onChange={(event) => form.set({ title: event.target.value })}
              required
              value={draft.title}
            />
          )}
        </Field>
        <RoleField
          onChange={(next) => form.set({ profile: next.id })}
          roles={roles}
          value={draft.profile}
        />
        <Field
          hint="The clone each run works in: owner/name, a clone's name or a path. Empty: the default repository; a worker needs one when there is no default."
          label="Repository"
          optional
        >
          {(attrs) => (
            <Input
              {...attrs}
              autoCapitalize="off"
              autoComplete="off"
              className="font-mono"
              onChange={(event) => form.set({ repo: event.target.value })}
              placeholder="Les-Sherpas/overlord · overlord · ~/code/work/overlord"
              spellCheck={false}
              value={draft.repo}
            />
          )}
        </Field>
        <Field error={form.modelError} label="Model" optional>
          {(attrs) => (
            <ModelPicker
              attrs={attrs}
              efforts={models.data?.efforts}
              explicitEffort={selection.effort}
              fallback={`Default model (${role?.default_model ?? "role default"})`}
              listed={models.data?.models}
              onPendingSelectionChange={form.setPendingSelection}
              onPickPair={(model, thinking) =>
                form.set({ model: model === null ? null : { model, thinking } })
              }
              pending={models.isPending}
              pendingSelection={form.pendingSelection}
              value={selection.model}
            />
          )}
        </Field>
        <Field announced={true} describedBy={hint} error={form.explainError} label="When">
          {(attrs) => (
            <>
              <div className="flex items-start gap-2">
                <Input
                  {...attrs}
                  autoComplete="off"
                  onChange={(event) => form.set({ when: event.target.value })}
                  onKeyDown={(event) => {
                    if (event.key === "Enter" && !event.metaKey && !event.ctrlKey) {
                      event.preventDefault();
                      form.explain();
                    }
                  }}
                  placeholder="every weekday at 9am · tous les lundis à 8h · 0 9 * * 1-5"
                  value={draft.when}
                />
                <Button
                  disabled={draft.when.trim() === "" || form.explaining}
                  onClick={form.explain}
                  type="button"
                  variant="outline"
                >
                  {form.explaining ? <Spinner aria-label="Reading" /> : null}
                  {form.explaining ? "Reading…" : "Explain"}
                </Button>
              </div>
              <PreviewCard form={form} id={hint} />
            </>
          )}
        </Field>
        <Field hint="What the role is asked to do each time it runs." label="Prompt">
          {(attrs) => (
            <Textarea
              {...attrs}
              className="min-h-24 font-mono text-xs"
              onChange={(event) => form.set({ prompt: event.target.value })}
              required
              value={draft.prompt}
            />
          )}
        </Field>
        <div className="flex items-center gap-2 font-mono text-xs">
          <Switch
            checked={draft.enabled}
            className="focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-solid focus-visible:outline-ring focus-visible:ring-0"
            id={enabledId}
            onCheckedChange={(enabled) => form.set({ enabled })}
          />
          <label htmlFor={enabledId}>Start enabled</label>
        </div>
      </div>
      <div className="flex shrink-0 flex-col gap-2 border-t border-border-faint bg-sidebar px-4 py-3">
        {form.saveError === null ? null : (
          <Callout title="Not saved" tone="fault">
            {form.saveError}
          </Callout>
        )}
        {form.blocker === null ? null : (
          <p className="text-muted-foreground text-xs">{form.blocker}</p>
        )}
        <div className="flex justify-end gap-2">
          <Button onClick={onCancel} type="button" variant="outline">
            Cancel
          </Button>
          <Button disabled={form.blocker !== null || form.saving} type="submit">
            {form.saving ? "Saving…" : "Save"}
          </Button>
        </div>
      </div>
    </form>
  );
}
