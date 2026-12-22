/**
 * The setup: one form on one page, two parts. Connect Mimic (its address and key) and pick one of its models, name the
 * workspace (a name is picked for it); one button creates it, starts its main session and opens
 * its chat. A project that has a workspace opens the way on to it instead; a create that stopped partway says so there.
 */

import type { Preflight, WorkspaceListing } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { NO_VOCAB } from "@overlord/api/vocab";
import { levelWord } from "@overlord/core/chat/thinking";
import { modelName, splitModelSelection } from "@overlord/core/models";
import { useSetupForm } from "@overlord/core/setup/form";
import { MIMIC_AUTO } from "@overlord/core/setup/model";
import { useSetupPage } from "@overlord/core/setup/page";
import { type Outcome, titleOf } from "@overlord/core/setup/steps";
import { word } from "@overlord/core/vocab";
import type { UseQueryResult } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { Shuffle } from "lucide-react";
import { type ReactNode, useEffect, useId, useRef } from "react";
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { Input } from "@/components/atoms/Input";
import { Spinner } from "@/components/atoms/Spinner";
import { Field } from "@/components/molecules/Field";
import { PageHeader } from "@/components/organisms/PageHeader";
import { ConfigureStep } from "./ConfigureStep";
import { ModelPart } from "./ModelPart";

type SetupSearch = { readonly project: string };

/** After this many seconds the pending line says the wait is still expected. */
const SLOW_S = 60;

/** One part of the form: its number, its title and what it is for on the left, its controls on the right. */
function Part({
  step,
  title,
  description,
  grow = false,
  children,
}: {
  readonly step: number;
  /** Takes the panel's free height, its content centred in it. */
  readonly grow?: boolean;
  readonly title: string;
  readonly description: ReactNode;
  readonly children: ReactNode;
}) {
  const id = useId();
  return (
    <section
      aria-labelledby={id}
      className={`grid gap-4 border-border-faint border-b px-6 py-5 md:grid-cols-[minmax(0,16rem)_minmax(0,1fr)] md:gap-8 ${grow ? "flex-1" : ""}`}
    >
      <div className="flex items-start gap-3">
        <span
          aria-hidden
          className="grid size-6 shrink-0 place-items-center rounded-sm border border-accent-border bg-accent font-mono font-semibold text-accent-foreground text-xs tabular-nums"
        >
          {step}
        </span>
        <div className="flex min-w-0 flex-col gap-0.5">
          <h2 className="font-semibold text-base" id={id}>
            {title}
          </h2>
          <p className="text-pretty font-sans text-muted-foreground">{description}</p>
        </div>
      </div>
      <div className="flex min-w-0 flex-col">{children}</div>
    </section>
  );
}

/** What the bar under the form says while nothing is running: what is left, else what the button will do. */
function Summary({
  blocker,
  name,
  model,
  listed,
}: {
  readonly blocker: string | null;
  readonly name: string;
  readonly model: string | null;
  readonly listed: readonly string[] | undefined;
}) {
  if (blocker !== null || model === null) {
    return <>{blocker ?? "Choose an AI model to continue."}</>;
  }
  const { model: base, effort } = splitModelSelection(model, listed);
  return (
    <>
      Creates <strong className="font-semibold text-foreground">{name.trim()}</strong> and starts
      its {word(NO_VOCAB, "main-session")} on{" "}
      <strong className="font-semibold text-foreground">
        {base === MIMIC_AUTO ? "Mimic" : modelName(base)}
      </strong>
      {effort === null ? "" : ` at ${levelWord(effort)} effort`}.
    </>
  );
}

/**
 * The form. "Create and start" waits for a session host that answers, a model, and a name nobody has; it keeps focus
 * while it works (`focusableWhenDisabled`), so a keyboard stays where it was and hears the outcome. A refusal after the
 * main session started leaves a workspace recorded: it is handed on as the outcome only when the workspaces read after
 * it hold the key, and the page then says so; a refusal before anything started stays here. Once created, the main
 * session's chat opens.
 */
function SetupForm({
  project,
  workspaces,
  check,
  onOutcome,
}: {
  readonly project: string;
  readonly workspaces: WorkspaceListing[];
  readonly check: UseQueryResult<Preflight>;
  readonly onOutcome: (outcome: Outcome) => void;
}) {
  const navigate = useNavigate();
  const summaryId = useId();
  const form = useSetupForm({
    check,
    onCreated: () => navigate({ search: { project }, to: "/" }),
    onOutcome,
    project,
    workspaces,
  });
  const { blocked, blocker, creating, elapsed, model, name, nameError } = form;
  const main = word(NO_VOCAB, "main-session");
  return (
    <form
      className="flex flex-1 flex-col overflow-hidden rounded-lg border bg-card"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        form.submit();
      }}
    >
      <Part
        description="Choose a model available to OMP. You can connect Mimic here or sign in to a provider with OMP."
        grow
        step={1}
        title={
          check.data?.checks.some((c) => c.id === "models" && c.ok)
            ? "Choose a model"
            : "Connect Mimic"
        }
      >
        <ModelPart
          model={model}
          modelError={form.modelError}
          models={form.models}
          onDraftChange={form.setModelPending}
          onModel={form.setPicked}
          project={project}
          query={check}
        />
      </Part>
      <Part
        description={
          <>
            Its project is <span className="font-mono">{project}</span>.
          </>
        }
        step={2}
        title={`Name the ${word(NO_VOCAB, "workspace")}`}
      >
        <Field
          error={nameError}
          hint="Picked for you. You can change it now or later in Settings."
          label="Name"
        >
          {(attrs) => (
            <div className="flex items-center gap-2">
              <Input
                {...attrs}
                autoComplete="off"
                className="min-w-0 flex-1"
                onChange={(e) => form.setName(e.target.value)}
                value={name}
              />
              <Button
                aria-label="Pick another name"
                onClick={form.shuffle}
                size="control"
                iconOnly
                type="button"
                variant="outline"
              >
                <Shuffle aria-hidden />
              </Button>
            </div>
          )}
        </Field>
      </Part>
      <div className="flex flex-col gap-2 bg-muted px-6 py-4">
        {form.createError === null ? null : (
          <div className="flex flex-col gap-0.5" role="alert">
            <p className="text-pretty text-destructive [overflow-wrap:anywhere]">
              {form.unsure
                ? `Creating stopped: ${form.createError}`
                : `Nothing was created: ${form.createError}`}
            </p>
            <p className="text-pretty font-sans text-muted-foreground">
              {form.unsure
                ? "Whether anything was created could not be read; reload the page to see."
                : "Change what the reason points to, then create again."}
            </p>
          </div>
        )}
        <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
          {/* Mounted before it speaks, so a screen reader announces the start. */}
          <p
            className="flex min-w-0 items-center gap-2 text-pretty text-muted-foreground"
            id={summaryId}
            role="status"
          >
            {creating ? (
              <>
                <Spinner aria-hidden="true" className="shrink-0" />
                <span>
                  {elapsed < SLOW_S
                    ? `Starting the ${main}; this can take a minute.`
                    : "Still starting; this can take a few minutes."}{" "}
                  <span aria-hidden className="tabular-nums">
                    {elapsed > 0 ? `${elapsed} s` : ""}
                  </span>
                </span>
              </>
            ) : (
              <span>
                <Summary
                  blocker={blocker}
                  listed={form.models.data?.models}
                  model={model}
                  name={name}
                />
              </span>
            )}
          </p>
          {/* Faded while it cannot act: the line beside it says what is left, and is read with it. */}
          <Button
            aria-describedby={blocked ? summaryId : undefined}
            className="aria-disabled:opacity-50"
            disabled={blocked || creating}
            focusableWhenDisabled
            type="submit"
          >
            {creating ? "Creating…" : "Create and start"}
          </Button>
        </div>
      </div>
    </form>
  );
}

/** The workspaces read still running, or failed with its retry. */
function WorkspacesUnread({
  workspaces,
}: {
  readonly workspaces: UseQueryResult<WorkspaceListing[]>;
}) {
  return workspaces.isError ? (
    <div className="flex flex-col items-start gap-3 text-sm">
      <ErrorLine className="text-pretty" size="inherit">
        This Mac's {word(NO_VOCAB, "workspace", { many: true })} could not be read:{" "}
        {messageOf(workspaces.error)}
      </ErrorLine>
      <Button
        disabled={workspaces.isFetching}
        focusableWhenDisabled
        onClick={() => void workspaces.refetch()}
        variant="outline"
      >
        {workspaces.isFetching ? "Reading…" : "Read them again"}
      </Button>
    </div>
  ) : (
    <p className="text-muted-foreground text-sm" role="status">
      Reading this Mac's {word(NO_VOCAB, "workspace", { many: true })}…
    </p>
  );
}

export function SetupPage({ search }: { readonly search: SetupSearch }) {
  const id = useId();
  const { project } = search;
  const { check, configure, creating, exists, keepOutcome, outcome, workspaces } =
    useSetupPage(project);
  const bodyRef = useRef<HTMLDivElement>(null);
  const shown = useRef<boolean | null>(null);
  // Focus moves to what follows the form when the workspace appears under it.
  useEffect(() => {
    if (exists === undefined) {
      return;
    }
    if (shown.current === false && exists) {
      bodyRef.current?.querySelector<HTMLElement>("[data-step-focus]")?.focus();
    }
    shown.current = exists;
  }, [exists]);
  if (workspaces.data === undefined || exists === undefined) {
    return <WorkspacesUnread workspaces={workspaces} />;
  }
  return (
    <section aria-labelledby={id} className="flex min-h-full flex-col gap-4 text-sm">
      <PageHeader
        headingId={id}
        title={titleOf(project, workspaces.data.find((r) => r.key === project)?.name, configure)}
      />
      <div aria-busy={creating} className="flex flex-1 flex-col" ref={bodyRef}>
        {configure ? (
          <ConfigureStep outcome={outcome} project={project} />
        ) : (
          <SetupForm
            check={check}
            onOutcome={keepOutcome}
            project={project}
            workspaces={workspaces.data}
          />
        )}
      </div>
    </section>
  );
}
