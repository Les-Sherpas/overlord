import { describedBy } from "@overlord/core/fieldIds";
import type { ControlProps } from "@overlord/core/settings/control";
import { type Prompt, usePromptEditor } from "@overlord/core/settings/prompt";
import { description, warningText } from "@overlord/core/settings/rows";
import { useId } from "react";
import { Button } from "@/components/atoms/Button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/atoms/Tabs";
import { Textarea } from "@/components/atoms/Textarea";
import { Callout } from "@/components/molecules/Callout";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/molecules/Dialog";
import { plural } from "@/lib/plural";

/**
 * A default system prompt: its state in the row's column (the shipped default, or overridden) and an editor in a
 * dialog. The editor holds the text that runs, the shipped default beside it to read or start from, and for a template
 * the placeholders it may read. Save writes the text as the override (text equal to the default is no override);
 * Revert to default drops the override, after a second click, as the text it drops can be long. Cancel or Escape
 * keeps nothing typed. The dialog closes once a write lands; a refused one leaves it open with the text, the refusal
 * under the row.
 */
export function PromptControl({
  row,
  write,
  reset,
  disabled,
  landed,
  describedBy: rowIds,
  error,
}: ControlProps) {
  const editor = usePromptEditor({ landed, reset, row });
  const {
    close,
    confirming,
    dirty,
    empty,
    missing,
    open,
    prompt,
    setOpen,
    setTab,
    setTyped,
    shipped,
    tab,
    typed,
    writable,
  } = editor;
  const errorId = useId();
  const titleId = useId();
  if (prompt === undefined) {
    return null;
  }
  const warning = warningText(row);
  return (
    <div className="flex flex-wrap items-center justify-between gap-2">
      <span className="text-muted-foreground text-sm">
        {row.changed ? "Overridden" : "Shipped default"}
        <span className="text-xs">
          {" "}
          · {editor.lines} {plural(editor.lines, "line", "lines")}
        </span>
      </span>
      <Button
        aria-describedby={rowIds}
        aria-label={`${writable ? "Edit" : "Read"} ${row.label}`}
        disabled={disabled}
        onClick={() => setOpen(true)}
        size="dense"
        variant="outline"
      >
        {writable ? "Edit" : "Read"}
      </Button>
      <Dialog onOpenChange={(next) => (next ? setOpen(true) : close())} open={open}>
        {/* On a phone the editor takes the whole screen: its text is long, and a centred box would leave it a strip. */}
        <DialogContent
          aria-labelledby={titleId}
          className="flex max-h-[min(92dvh,60rem)] flex-col sm:max-w-[min(64rem,calc(100%-2rem))] max-md:top-0 max-md:left-0 max-md:h-dvh max-md:max-h-none max-md:max-w-none max-md:translate-x-0 max-md:translate-y-0 max-md:rounded-none max-md:border-0"
        >
          <DialogHeader>
            <DialogTitle id={titleId}>{row.label}</DialogTitle>
            <DialogDescription className="max-w-measure text-pretty">
              {description(row)}
            </DialogDescription>
            {warning === "" ? null : <p className="text-foreground text-sm">{warning}</p>}
          </DialogHeader>
          <Tabs className="min-h-0 flex-1" onValueChange={(v) => setTab(String(v))} value={tab}>
            {/* A phone's tabs say one word each, so all three fit at 320px; the full words stay their names. */}
            <TabsList className="max-w-full justify-start overflow-x-auto">
              <TabsTrigger aria-label={row.changed ? "Your override" : "Running"} value="running">
                {row.changed ? (
                  <>
                    <span className="max-md:hidden">Your override</span>
                    <span className="md:hidden">Override</span>
                  </>
                ) : (
                  "Running"
                )}
              </TabsTrigger>
              <TabsTrigger aria-label="Shipped default" value="default">
                <span className="max-md:hidden">Shipped default</span>
                <span className="md:hidden">Default</span>
              </TabsTrigger>
              {prompt.kind === "template" ? (
                <TabsTrigger value="placeholders">Placeholders</TabsTrigger>
              ) : null}
            </TabsList>
            <TabsContent className="flex min-h-0 flex-col gap-1.5" value="running">
              <Textarea
                aria-describedby={describedBy(missing.length > 0 && errorId)}
                aria-invalid={missing.length > 0 || (dirty && empty)}
                aria-label={`${row.label}, the text that runs`}
                className="field-sizing-fixed h-[min(60dvh,40rem)] resize-none font-mono text-xs leading-relaxed"
                disabled={disabled || !writable}
                onChange={(e) => setTyped(e.target.value)}
                spellCheck={false}
                value={typed}
              />
              {missing.length > 0 ? (
                <p className="text-muted-foreground text-xs" id={errorId}>
                  Keep {missing.map((n) => `{{ ${n} }}`).join(", ")}: the prompt is not itself
                  without {missing.length === 1 ? "it" : "them"}.
                </p>
              ) : null}
            </TabsContent>
            <TabsContent className="flex min-h-0 flex-col gap-1.5" value="default">
              <Textarea
                aria-label={`${row.label}, the shipped default`}
                className="field-sizing-fixed h-[min(60dvh,40rem)] resize-none bg-muted font-mono text-xs leading-relaxed"
                readOnly
                spellCheck={false}
                value={shipped}
              />
              {writable && typed !== shipped ? (
                <div>
                  <Button
                    disabled={disabled}
                    onClick={editor.startFromDefault}
                    size="dense"
                    variant="outline"
                  >
                    Start from the default
                  </Button>
                </div>
              ) : null}
            </TabsContent>
            {prompt.kind === "template" ? (
              <TabsContent className="h-[min(60dvh,40rem)] overflow-auto" value="placeholders">
                <Placeholders prompt={prompt} />
              </TabsContent>
            ) : null}
          </Tabs>
          {error === undefined ? null : (
            <Callout className="max-w-none" title="Not saved" tone="fault">
              {error}
            </Callout>
          )}
          <DialogFooter className="sm:justify-between">
            <div className="flex flex-wrap items-center gap-2">
              {writable && row.changed && reset !== null ? (
                <Button
                  disabled={disabled}
                  onClick={editor.pressRevert}
                  variant={confirming ? "destructive" : "ghost"}
                >
                  {confirming ? "Drop the override" : "Revert to default"}
                </Button>
              ) : null}
              {confirming ? (
                <span className="text-muted-foreground text-xs">Your text is not kept.</span>
              ) : null}
            </div>
            <div className="flex flex-col-reverse gap-2 sm:flex-row">
              <Button onClick={close} variant="outline">
                {writable ? "Cancel" : "Close"}
              </Button>
              {writable ? (
                <Button
                  disabled={disabled || !dirty || empty || missing.length > 0}
                  onClick={() => write(typed)}
                >
                  Save
                </Button>
              ) : null}
            </div>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

/** What a template may read: its own values, each with what fills it, then the Vocabulary section's words. */
function Placeholders({ prompt }: { readonly prompt: Prompt }) {
  return (
    <div className="flex flex-col gap-4 py-1">
      <dl className="grid grid-cols-[max-content_minmax(0,1fr)] gap-x-4 gap-y-2 text-sm">
        {prompt.placeholders.map((p) => (
          <div className="contents" key={p.name}>
            <dt className="font-mono text-xs leading-5">
              {`{{ ${p.name} }}`}
              {prompt.required.includes(p.name) ? (
                <span className="ml-2 font-sans text-2xs text-muted-foreground">required</span>
              ) : null}
            </dt>
            <dd className="text-pretty text-muted-foreground">{p.what}</dd>
          </div>
        ))}
      </dl>
      {prompt.words.length === 0 ? null : (
        <div className="flex flex-col gap-1.5">
          <p className="text-muted-foreground text-xs">The words the Vocabulary section sets:</p>
          <p className="font-mono text-xs leading-relaxed [overflow-wrap:anywhere]">
            {prompt.words.map((w) => `{{ ${w} }}`).join("  ")}
          </p>
        </div>
      )}
    </div>
  );
}
