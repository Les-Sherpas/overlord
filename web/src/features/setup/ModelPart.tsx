import type { Models, Preflight } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { NO_VOCAB } from "@overlord/api/vocab";
import { useMimicForm } from "@overlord/core/setup/form";
import { MIMIC_DEFAULT_URL } from "@overlord/core/setup/model";
import { word } from "@overlord/core/vocab";
import type { UseQueryResult } from "@tanstack/react-query";
import { CircleCheck } from "lucide-react";
import { useId, useState } from "react";
import { Alert } from "@/components/atoms/Alert";
import { Badge } from "@/components/atoms/Badge";
import { Button, buttonVariants } from "@/components/atoms/Button";
import { Card } from "@/components/atoms/Card";
import { Input } from "@/components/atoms/Input";
import { Spinner } from "@/components/atoms/Spinner";
import { Field } from "@/components/molecules/Field";
import { ModelPicker } from "@/components/organisms/ModelPicker";
import { ConnectClaudeAccount } from "../usage/ConnectClaudeAccount";
import { TechnicalDetail } from "./TechnicalDetail";

type Check = Preflight["checks"][number];

const SESSIONS = word(NO_VOCAB, "session", { many: true });
const SESSIONS_UP = word(NO_VOCAB, "session", { many: true, sentence: true });

/**
 * Mimic's address and key: overlordd checks the key with Mimic, keeps both, and writes the models omp reads. A group,
 * not a form: it sits inside the page's form, and a form in a form is invalid, so Connect is a plain button and Enter
 * in a field connects here instead of creating the workspace.
 */
function MimicForm({ data }: { readonly data: Preflight }) {
  const form = useMimicForm(data);
  const { says } = form;
  const missingId = useId();
  return (
    <fieldset
      aria-label="Mimic connection"
      className="flex min-w-0 flex-col gap-3"
      onKeyDown={(e) => {
        if (
          e.key === "Enter" &&
          e.target instanceof HTMLInputElement &&
          !e.nativeEvent.isComposing
        ) {
          e.preventDefault();
          form.submit();
        }
      }}
    >
      {/* A fault is a line that wraps, the address in full, with what to do next; Connected stays a badge. */}
      {says === null ? null : says.tone === "ok" ? (
        <p role="status">
          <Badge variant={says.tone}>{says.text}</Badge>
        </p>
      ) : (
        <div className="flex flex-col gap-0.5" role="status">
          <p className="font-medium text-pretty text-destructive wrap-anywhere">{says.text}</p>
          {says.fix === null ? null : (
            <p className="font-sans text-pretty text-muted-foreground">{says.fix}</p>
          )}
        </div>
      )}
      <Field
        hint={`Mimic on this Mac answers at ${MIMIC_DEFAULT_URL}; a shared Mimic at its https address.`}
        label="Mimic address"
      >
        {(attrs) => (
          <Input
            {...attrs}
            autoCapitalize="off"
            autoComplete="off"
            autoCorrect="off"
            inputMode="url"
            onChange={(e) => form.setUrl(e.target.value)}
            spellCheck={false}
            value={form.url}
          />
        )}
      </Field>
      <Field
        error={form.refusal}
        hint="Checked with Mimic, then kept on this Mac, readable by you only."
        label="Mimic key"
      >
        {(attrs) => (
          <div className="flex items-center gap-2">
            <Input
              {...attrs}
              autoComplete="off"
              className="min-w-0 flex-1"
              onChange={(e) => form.setKey(e.target.value)}
              spellCheck={false}
              type="password"
              value={form.key}
            />
            {/* Faded while it cannot act, the reason said under the field and read with the button. */}
            <Button
              aria-describedby={form.missing === null ? undefined : missingId}
              className="aria-disabled:opacity-50"
              disabled={form.empty || form.pending}
              focusableWhenDisabled
              onClick={form.submit}
              type="button"
            >
              {form.pending ? "Checking…" : "Connect"}
            </Button>
          </div>
        )}
      </Field>
      {form.missing === null ? null : (
        <p className="-mt-1.5 text-muted-foreground text-xs" id={missingId}>
          {form.missing}
        </p>
      )}
      {data.contact === undefined ? null : (
        <a
          className={buttonVariants({ className: "self-start", variant: "outline" })}
          href={data.contact}
        >
          Ask your administrator
        </a>
      )}
    </fieldset>
  );
}

/** What the model field needs: the models the agent lists, and what to do when they could not be read. */
function ModelField({
  effort,
  models,
  model,
  modelError,
  onDraftChange,
  onModel,
}: {
  readonly effort: string | null;
  readonly models: UseQueryResult<Models>;
  readonly model: string | null;
  readonly modelError: string | null;
  readonly onDraftChange: (pending: boolean) => void;
  readonly onModel: (model: string | null, effort: string | null) => void;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <Field
        error={modelError}
        hint="What the sessions run on. You can change it later in Settings."
        label="Model"
      >
        {(attrs) => (
          <ModelPicker
            attrs={attrs}
            efforts={models.data?.efforts}
            explicitEffort={effort}
            listed={models.data?.models}
            onDraftChange={onDraftChange}
            onPickPair={onModel}
            pending={models.isPending}
            value={model}
          />
        )}
      </Field>
      {models.isError ? (
        <div className="flex flex-wrap items-center gap-2" role="alert">
          <span className="text-pretty text-destructive">
            The models could not be read: {messageOf(models.error)}
          </span>
          <Button
            disabled={models.isFetching}
            focusableWhenDisabled
            onClick={() => void models.refetch()}
            type="button"
            variant="outline"
          >
            {models.isFetching ? "Reading…" : "Read the models again"}
          </Button>
        </div>
      ) : null}
    </div>
  );
}

/** The session host not answering: what it means, and Check again. */
function HostDown({
  check,
  rechecking,
  recheck,
}: {
  readonly check: Check;
  readonly rechecking: boolean;
  readonly recheck: () => void;
}) {
  return (
    <Card className="gap-3 px-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-semibold">{SESSIONS_UP}</h3>
        <Badge variant="destructive">Not answering</Badge>
      </div>
      <p className="max-w-prose text-pretty font-sans text-muted-foreground">
        The service that runs {SESSIONS} on this Mac is not answering. It restarts on its own within
        a minute, and an upgrade restarts it too.
      </p>
      <div className="flex flex-wrap items-center gap-3">
        <Button disabled={rechecking} focusableWhenDisabled onClick={recheck}>
          {rechecking ? "Checking…" : "Check again"}
        </Button>
        <TechnicalDetail text={check.detail} />
      </div>
    </Card>
  );
}

/** A preflight read that failed: in words, with the error's own words folded. */
function ReadFailed({ said, error }: { readonly said: string; readonly error: unknown }) {
  return (
    <div className="flex flex-col gap-1">
      <Alert className="text-sm" variant="destructive">
        {said}
      </Alert>
      <TechnicalDetail text={messageOf(error)} />
    </div>
  );
}

/**
 * The AI model part's content: Mimic's address and key as one form, or, once Mimic answers with its key, that it is
 * connected, or the Claude sign-in while it has no account; whenever the catalog lists models, they are one picker
 * away. A session host that is down shows what to run and Check again. The part reads again by itself on focus and
 * while it waits on a model.
 */
export function ModelPart({
  effort,
  project,
  query,
  models,
  model,
  modelError,
  onDraftChange,
  onModel,
}: {
  readonly effort: string | null;
  readonly project: string;
  readonly query: UseQueryResult<Preflight>;
  readonly models: UseQueryResult<Models>;
  readonly model: string | null;
  readonly modelError: string | null;
  readonly onDraftChange: (pending: boolean) => void;
  readonly onModel: (model: string | null, effort: string | null) => void;
}) {
  const [rechecking, setRechecking] = useState(false);
  const data = query.data;
  const recheck = () => {
    setRechecking(true);
    void query.refetch().finally(() => setRechecking(false));
  };
  if (data === undefined) {
    return query.isError ? (
      <div className="flex flex-col items-start gap-3">
        <ReadFailed error={query.error} said="The checks could not run." />
        <Button disabled={rechecking} focusableWhenDisabled onClick={recheck}>
          {rechecking ? "Checking…" : "Check again"}
        </Button>
      </div>
    ) : (
      <p className="flex items-center gap-2 text-muted-foreground" role="status">
        <Spinner aria-hidden="true" />
        Checking this Mac…
      </p>
    );
  }
  const host = data.checks.find((c) => c.id === "session-host");
  const modelsOk = data.checks.find((c) => c.id === "models")?.ok === true;
  return (
    <div className="flex flex-1 flex-col gap-4">
      {query.isError ? (
        <ReadFailed
          error={query.error}
          said="The last check could not run; what shows is from the one before."
        />
      ) : null}
      {host !== undefined && !host.ok ? (
        <HostDown check={host} recheck={recheck} rechecking={rechecking} />
      ) : null}
      {data.mimic === "connected" && modelsOk ? (
        <p className="flex items-center gap-2" role="status">
          <CircleCheck aria-hidden className="size-5 text-ok-core" />
          Connected through Mimic{data.mimicUrl === undefined ? "" : ` at ${data.mimicUrl}`}
        </p>
      ) : modelsOk ? null : data.mimic === "no-account" ? (
        <ConnectClaudeAccount project={project} />
      ) : (
        <MimicForm data={data} />
      )}
      {modelsOk ? (
        <ModelField
          effort={effort}
          model={model}
          modelError={modelError}
          models={models}
          onDraftChange={onDraftChange}
          onModel={onModel}
        />
      ) : null}
    </div>
  );
}
