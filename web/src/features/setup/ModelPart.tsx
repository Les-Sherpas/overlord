import type { Models, Preflight } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { NO_VOCAB } from "@overlord/api/vocab";
import { useMimicForm } from "@overlord/core/setup/form";
import { MIMIC_DEFAULT_URL } from "@overlord/core/setup/model";
import { word } from "@overlord/core/vocab";
import type { UseQueryResult } from "@tanstack/react-query";
import { CircleCheck, Loader2 } from "lucide-react";
import { useId, useState } from "react";
import { Alert } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button, buttonVariants } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { ConnectClaudeAccount } from "../usage/ConnectClaudeAccount";
import { TechnicalDetail } from "./Detail";
import { Field } from "./Field";
import { ModelPicker } from "./ModelPicker";
import { setupPageText } from "./setup.i18n";

type Check = Preflight["checks"][number];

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
      aria-label={setupPageText("mimicConnection")}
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
        error={null}
        hint={
          <span className="text-xs">
            {setupPageText("addressHint", { url: MIMIC_DEFAULT_URL })}
          </span>
        }
        label={setupPageText("mimicAddress")}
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
        hint={<span className="text-xs">{setupPageText("keyHint")}</span>}
        label={setupPageText("mimicKey")}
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
              {setupPageText(form.pending ? "checking" : "connect")}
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
          {setupPageText("askAdmin")}
        </a>
      )}
    </fieldset>
  );
}

/** What the model field needs: the models the agent lists, and what to do when they could not be read. */
function ModelField({
  models,
  model,
  onModel,
}: {
  readonly models: UseQueryResult<Models>;
  readonly model: string | null;
  readonly onModel: (model: string) => void;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <Field
        error={null}
        hint={setupPageText("modelHint", { sessions: word(NO_VOCAB, "session", { many: true }) })}
        label={setupPageText("model")}
      >
        {(attrs) => (
          <ModelPicker
            attrs={attrs}
            listed={models.data?.models}
            onPick={onModel}
            pending={models.isPending}
            value={model ?? ""}
          />
        )}
      </Field>
      {models.isError ? (
        <div className="flex flex-wrap items-center gap-2" role="alert">
          <span className="text-pretty text-destructive">
            {setupPageText("modelsUnread", { error: messageOf(models.error) })}
          </span>
          <Button
            disabled={models.isFetching}
            focusableWhenDisabled
            onClick={() => void models.refetch()}
            type="button"
            variant="outline"
          >
            {setupPageText(models.isFetching ? "reading" : "readModelsAgain")}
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
        <h3 className="font-semibold">
          {word(NO_VOCAB, "session", { many: true, sentence: true })}
        </h3>
        <Badge variant="destructive">{setupPageText("notAnswering")}</Badge>
      </div>
      <p className="max-w-prose text-pretty font-sans text-muted-foreground">
        {setupPageText("hostDown", { sessions: word(NO_VOCAB, "session", { many: true }) })}
      </p>
      <div className="flex flex-wrap items-center gap-3">
        <Button disabled={rechecking} focusableWhenDisabled onClick={recheck}>
          {setupPageText(rechecking ? "checking" : "checkAgain")}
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
  project,
  query,
  models,
  model,
  onModel,
}: {
  readonly project: string;
  readonly query: UseQueryResult<Preflight>;
  readonly models: UseQueryResult<Models>;
  readonly model: string | null;
  readonly onModel: (model: string) => void;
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
        <ReadFailed error={query.error} said={setupPageText("checksFailed")} />
        <Button disabled={rechecking} focusableWhenDisabled onClick={recheck}>
          {setupPageText(rechecking ? "checking" : "checkAgain")}
        </Button>
      </div>
    ) : (
      <p className="flex items-center gap-2 text-muted-foreground" role="status">
        <Loader2 aria-hidden className="size-4 animate-spin motion-reduce:animate-none" />
        {setupPageText("checkingMac")}
      </p>
    );
  }
  const host = data.checks.find((c) => c.id === "session-host");
  const modelsOk = data.checks.find((c) => c.id === "models")?.ok === true;
  return (
    <div className="flex flex-1 flex-col gap-4">
      {query.isError ? (
        <ReadFailed error={query.error} said={setupPageText("lastCheckFailed")} />
      ) : null}
      {host !== undefined && !host.ok ? (
        <HostDown check={host} recheck={recheck} rechecking={rechecking} />
      ) : null}
      {data.mimic === "connected" && modelsOk ? (
        <p className="flex items-center gap-2" role="status">
          <CircleCheck aria-hidden className="size-5 text-ok-core" />
          {data.mimicUrl === undefined
            ? setupPageText("connectedThrough")
            : setupPageText("connectedAt", { url: data.mimicUrl })}
        </p>
      ) : data.mimic === "no-account" ? (
        <ConnectClaudeAccount project={project} />
      ) : (
        <MimicForm data={data} />
      )}
      {modelsOk ? <ModelField model={model} models={models} onModel={onModel} /> : null}
    </div>
  );
}
