import type { Question } from "@overlord/api/client/types.gen";
import type { AskReply } from "@overlord/core/asks/parseForm";
import { valueProblem } from "@overlord/core/questions/question";
import { cn } from "cn";
import { type FormEvent, type ReactNode, useId, useState } from "react";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { Input } from "@/components/atoms/Input";
import { Textarea } from "@/components/atoms/Textarea";
import { CopyButton } from "@/components/molecules/CopyButton";
import { InlineText } from "./InlineText";

type Template<T extends Question["template"]> = Extract<Question, { template: T }>;
export type Data = Readonly<Record<string, unknown>>;

const ROW =
  "-mx-1 flex min-h-7 items-start gap-2 rounded-md px-1 py-0.5 pointer-coarse:min-h-11 pointer-coarse:items-center";
export const WRAP = "[overflow-wrap:anywhere] text-pretty";

/** What every template body gets: its question, what was answered, whether it is read-only, and the shared parts. */
export type BodyProps<Q> = {
  readonly q: Q;
  readonly answer: Data | null;
  readonly disabled: boolean;
  readonly submit: (data: AskReply) => void;
  /** The optional note field, drawn between the fields and the buttons. */
  readonly note: ReactNode;
  /** The dismiss control, drawn at the end of the button row. */
  readonly trailing: ReactNode;
  /** Marks the send button the reader's ⌘↵ presses. */
  readonly primary: boolean;
};

const textOf = (data: Data | null, key: string): string | null => {
  const value = data?.[key];
  return typeof value === "string" ? value : null;
};

function Actions({
  children,
  trailing,
}: {
  readonly children: ReactNode;
  readonly trailing: ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center gap-2">
      {children}
      {trailing}
    </div>
  );
}

function OptionRow({
  name,
  option,
  checked,
  recommended,
  disabled,
  onSelect,
}: {
  readonly name: string;
  readonly option: { readonly id: string; readonly label: string; readonly why: string | null };
  readonly checked: boolean;
  readonly recommended: boolean;
  readonly disabled: boolean;
  readonly onSelect: () => void;
}) {
  return (
    <label className={cn(ROW, disabled ? null : "hover:bg-muted")}>
      <input
        checked={checked}
        className="mt-0.5 size-4 shrink-0 accent-primary pointer-coarse:mt-0"
        disabled={disabled}
        name={name}
        onChange={onSelect}
        type="radio"
        value={option.id}
      />
      <span className={cn("flex min-w-0 flex-col", WRAP)}>
        <span className={cn(disabled && !checked && "text-muted-foreground")}>
          {option.label}
          {recommended ? (
            <Badge className="ml-2 align-middle" variant="accent">
              Recommended
            </Badge>
          ) : null}
        </span>
        {option.why === null ? null : (
          <span className="text-muted-foreground text-xs">
            <InlineText text={option.why} />
          </span>
        )}
      </span>
    </label>
  );
}

type Option = Template<"choice">["options"][number];

function OptionGroup({
  name,
  legend,
  options,
  recommended,
  value,
  disabled,
  onSelect,
}: {
  readonly name: string;
  readonly legend: string;
  readonly options: readonly Option[];
  readonly recommended: string;
  readonly value: string | null;
  readonly disabled: boolean;
  readonly onSelect: (id: string) => void;
}) {
  return (
    <fieldset className="flex min-w-0 flex-col gap-0.5" disabled={disabled}>
      <legend className={cn("mb-1 font-medium", WRAP)}>{legend}</legend>
      {options.map((option) => (
        <OptionRow
          checked={value === option.id}
          disabled={disabled}
          key={option.id}
          name={name}
          onSelect={() => onSelect(option.id)}
          option={option}
          recommended={option.id === recommended}
        />
      ))}
    </fieldset>
  );
}

function GoBody({ q, answer, disabled, submit, note, trailing }: BodyProps<Template<"go">>) {
  const said = textOf(answer, "action");
  return (
    <>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1">
        <dt className="text-muted-foreground">A yes sets going</dt>
        <dd className={WRAP}>
          <InlineText text={q.sets_going} />
        </dd>
        <dt className="text-muted-foreground">Undone by</dt>
        <dd className={WRAP}>
          <InlineText text={q.reversal} />
        </dd>
      </dl>
      {note}
      <Actions trailing={trailing}>
        <Button
          aria-pressed={said === null ? undefined : said === "go"}
          disabled={disabled}
          onClick={() => submit({ action: "go" })}
          size="dense"
          type="button"
          variant="default"
        >
          Go
        </Button>
        <Button
          aria-pressed={said === null ? undefined : said === "hold"}
          disabled={disabled}
          onClick={() => submit({ action: "hold" })}
          size="dense"
          type="button"
          variant="outline"
        >
          Not now
        </Button>
      </Actions>
    </>
  );
}

function ChoiceBody({
  q,
  answer,
  disabled,
  submit,
  note,
  trailing,
  primary,
}: BodyProps<Template<"choice">>) {
  const name = useId();
  const [picked, setPicked] = useState(textOf(answer, "choice") ?? q.recommended);
  return (
    <>
      <OptionGroup
        disabled={disabled}
        legend="Options"
        name={name}
        onSelect={setPicked}
        options={q.options}
        recommended={q.recommended}
        value={picked}
      />
      {note}
      <Actions trailing={trailing}>
        <Button
          data-reader-primary={primary && !disabled ? "" : undefined}
          disabled={disabled}
          onClick={() => submit({ choice: picked })}
          size="dense"
          type="button"
        >
          Send
        </Button>
      </Actions>
    </>
  );
}

function MultiBody({
  q,
  answer,
  disabled,
  submit,
  note,
  trailing,
  primary,
}: BodyProps<Template<"multi">>) {
  const name = useId();
  const [picked, setPicked] = useState<Readonly<Record<string, string>>>(() =>
    Object.fromEntries(
      q.decisions.map((d) => [d.id, textOf(answer, d.id) ?? d.recommended] as const),
    ),
  );
  const complete = q.decisions.every((d) => d.options.some((o) => o.id === picked[d.id]));
  return (
    <>
      {q.decisions.map((decision) => (
        <OptionGroup
          disabled={disabled}
          key={decision.id}
          legend={decision.title}
          name={`${name}-${decision.id}`}
          onSelect={(id) => setPicked({ ...picked, [decision.id]: id })}
          options={decision.options}
          recommended={decision.recommended}
          value={picked[decision.id] ?? null}
        />
      ))}
      {note}
      <Actions trailing={trailing}>
        <Button
          data-reader-primary={primary && !disabled ? "" : undefined}
          disabled={disabled || !complete}
          onClick={() => submit({ ...picked })}
          size="dense"
          type="button"
        >
          Send
        </Button>
      </Actions>
    </>
  );
}

function ValueBody({
  q,
  answer,
  disabled,
  submit,
  note,
  trailing,
  primary,
}: BodyProps<Template<"value">>) {
  const id = useId();
  const [value, setValue] = useState(textOf(answer, "value") ?? q.default ?? "");
  const problem = valueProblem(q.input, value);
  const send = (event: FormEvent) => {
    event.preventDefault();
    if (!disabled && problem === null) {
      submit({ value: value.trim() });
    }
  };
  return (
    <form className="flex flex-col gap-3" onSubmit={send}>
      <div className="flex max-w-sm flex-col gap-1">
        <label className={cn("font-medium", WRAP)} htmlFor={id}>
          {q.label}
        </label>
        <Input
          aria-describedby={value.trim() !== "" && problem !== null ? `${id}-problem` : undefined}
          aria-invalid={value.trim() !== "" && problem !== null}
          disabled={disabled}
          id={id}
          onChange={(event) => setValue(event.target.value)}
          step={q.input === "number" ? "any" : undefined}
          type={q.input}
          value={value}
        />
        {value.trim() !== "" && problem !== null ? (
          <ErrorLine id={`${id}-problem`} size="xs">
            {problem}
          </ErrorLine>
        ) : null}
      </div>
      {note}
      <Actions trailing={trailing}>
        <Button
          data-reader-primary={primary && !disabled ? "" : undefined}
          disabled={disabled || problem !== null}
          size="dense"
          type="submit"
        >
          Send
        </Button>
      </Actions>
    </form>
  );
}

function DraftBody({
  q,
  answer,
  disabled,
  submit,
  note,
  trailing,
  primary,
}: BodyProps<Template<"draft">>) {
  const id = useId();
  const [text, setText] = useState(textOf(answer, "text") ?? q.text);
  return (
    <>
      <p className={WRAP}>
        <span className="text-muted-foreground">To: </span>
        <InlineText text={q.to} />
      </p>
      <Textarea
        aria-label="Draft"
        className="min-h-32 max-w-[68ch] text-sm"
        disabled={disabled}
        id={id}
        onChange={(event) => setText(event.target.value)}
        value={text}
      />
      {q.attachments.length === 0 ? null : (
        <ul aria-label="Attachments" className="flex flex-col gap-0.5">
          {q.attachments.map((attachment) => (
            <li className={WRAP} key={`${attachment.name}\n${attachment.url ?? ""}`}>
              {attachment.url === null ? (
                attachment.name
              ) : (
                <a
                  className="text-primary underline underline-offset-2"
                  href={attachment.url}
                  rel="noopener noreferrer"
                  target="_blank"
                >
                  {attachment.name}
                </a>
              )}
            </li>
          ))}
        </ul>
      )}
      {note}
      <Actions trailing={trailing}>
        <Button
          data-reader-primary={primary && !disabled ? "" : undefined}
          disabled={disabled || text.trim() === ""}
          onClick={() => submit({ action: "send", text })}
          size="dense"
          type="button"
        >
          Send
        </Button>
        <Button
          disabled={disabled}
          onClick={() => submit({ action: "hold" })}
          size="dense"
          type="button"
          variant="outline"
        >
          Hold
        </Button>
      </Actions>
    </>
  );
}

function DoneBody({ q, disabled, submit, note, trailing, primary }: BodyProps<Template<"done">>) {
  return (
    <>
      <div className="flex max-w-[68ch] items-start gap-2 rounded-md border border-border bg-muted p-2">
        <code className="min-w-0 flex-1 whitespace-pre-wrap font-mono text-xs [overflow-wrap:anywhere]">
          {q.command}
        </code>
        <CopyButton label="the command" size="inline" text={q.command} />
      </div>
      {note}
      <Actions trailing={trailing}>
        <Button
          data-reader-primary={primary && !disabled ? "" : undefined}
          disabled={disabled}
          onClick={() => submit({ action: "done" })}
          size="dense"
          type="button"
        >
          Done
        </Button>
      </Actions>
    </>
  );
}

/** The controls of a question's template: its fields, then the note, then the buttons and the dismiss. */
export function QuestionBody(props: BodyProps<Question>) {
  const { q } = props;
  switch (q.template) {
    case "go":
      return <GoBody {...props} q={q} />;
    case "choice":
      return <ChoiceBody {...props} q={q} />;
    case "multi":
      return <MultiBody {...props} q={q} />;
    case "value":
      return <ValueBody {...props} q={q} />;
    case "draft":
      return <DraftBody {...props} q={q} />;
    case "done":
      return <DoneBody {...props} q={q} />;
  }
}
