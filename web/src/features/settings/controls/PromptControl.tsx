import { describedBy } from "@overlord/core/fieldIds";
import type { ControlProps } from "@overlord/core/settings/control";
import { type Prompt, usePromptEditor } from "@overlord/core/settings/prompt";
import { description, warningText } from "@overlord/core/settings/rows";
import { useId } from "react";
import { Callout } from "@/components/panel/Callout";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import { controlsText } from "./controls.i18n";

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
        {controlsText(row.changed ? "overridden" : "shippedDefault")}
        <span className="text-xs"> · {controlsText("lines", { n: editor.lines })}</span>
      </span>
      <Button
        aria-describedby={rowIds}
        aria-label={controlsText(writable ? "editNamed" : "readNamed", { name: row.label })}
        disabled={disabled}
        onClick={() => setOpen(true)}
        size="sm"
        variant="outline"
      >
        {controlsText(writable ? "edit" : "read")}
      </Button>
      <Dialog onOpenChange={(next) => (next ? setOpen(true) : close())} open={open}>
        {/* On a phone the editor takes the whole screen: its text is long, and a centred box would leave it a strip. */}
        <DialogContent
          aria-labelledby={titleId}
          className="flex max-h-[min(92dvh,60rem)] flex-col sm:max-w-[min(64rem,calc(100%-2rem))] max-md:top-0 max-md:left-0 max-md:h-dvh max-md:max-h-none max-md:max-w-none max-md:translate-x-0 max-md:translate-y-0 max-md:rounded-none max-md:border-0"
        >
          <DialogHeader>
            <DialogTitle id={titleId}>{row.label}</DialogTitle>
            <DialogDescription className="max-w-[72ch] text-pretty">
              {description(row)}
            </DialogDescription>
            {warning === "" ? null : <p className="text-foreground text-sm">{warning}</p>}
          </DialogHeader>
          <Tabs className="min-h-0 flex-1" onValueChange={(v) => setTab(String(v))} value={tab}>
            {/* A phone's tabs say one word each, so all three fit at 320px; the full words stay their names. */}
            <TabsList className="max-w-full justify-start overflow-x-auto">
              <TabsTrigger
                aria-label={controlsText(row.changed ? "yourOverride" : "running")}
                value="running"
              >
                {row.changed ? (
                  <>
                    <span className="max-md:hidden">{controlsText("yourOverride")}</span>
                    <span className="md:hidden">{controlsText("override")}</span>
                  </>
                ) : (
                  controlsText("running")
                )}
              </TabsTrigger>
              <TabsTrigger aria-label={controlsText("shippedDefault")} value="default">
                <span className="max-md:hidden">{controlsText("shippedDefault")}</span>
                <span className="md:hidden">{controlsText("default")}</span>
              </TabsTrigger>
              {prompt.kind === "template" ? (
                <TabsTrigger value="placeholders">{controlsText("placeholders")}</TabsTrigger>
              ) : null}
            </TabsList>
            <TabsContent className="flex min-h-0 flex-col gap-1.5" value="running">
              <Textarea
                aria-describedby={describedBy(missing.length > 0 && errorId)}
                aria-invalid={missing.length > 0 || (dirty && empty)}
                aria-label={controlsText("textThatRuns", { name: row.label })}
                className="field-sizing-fixed h-[min(60dvh,40rem)] resize-none font-mono text-xs leading-relaxed"
                disabled={disabled || !writable}
                onChange={(e) => setTyped(e.target.value)}
                spellCheck={false}
                value={typed}
              />
              {missing.length > 0 ? (
                <p className="text-muted-foreground text-xs" id={errorId}>
                  {controlsText("keepPlaceholders", {
                    n: missing.length,
                    names: missing.map((n) => `{{ ${n} }}`).join(", "),
                  })}
                </p>
              ) : null}
            </TabsContent>
            <TabsContent className="flex min-h-0 flex-col gap-1.5" value="default">
              <Textarea
                aria-label={controlsText("theShippedDefault", { name: row.label })}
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
                    size="sm"
                    variant="outline"
                  >
                    {controlsText("startFromDefault")}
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
            <Callout className="max-w-none" title={controlsText("notSaved")} tone="fault">
              {error}
            </Callout>
          )}
          <DialogFooter className="sm:justify-between">
            <div className="flex flex-wrap items-center gap-2">
              {writable && row.changed && reset !== null ? (
                <Button
                  disabled={disabled}
                  onClick={editor.pressRevert}
                  // i18n-ignore: button variants
                  variant={confirming ? "destructive" : "ghost"}
                >
                  {controlsText(confirming ? "dropOverride" : "revertToDefault")}
                </Button>
              ) : null}
              {confirming ? (
                <span className="text-muted-foreground text-xs">{controlsText("textNotKept")}</span>
              ) : null}
            </div>
            <div className="flex flex-col-reverse gap-2 sm:flex-row">
              <Button onClick={close} variant="outline">
                {controlsText(writable ? "cancel" : "close")}
              </Button>
              {writable ? (
                <Button
                  disabled={disabled || !dirty || empty || missing.length > 0}
                  onClick={() => write(typed)}
                >
                  {controlsText("save")}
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
                <span className="ml-2 font-sans text-2xs text-muted-foreground">
                  {controlsText("required")}
                </span>
              ) : null}
            </dt>
            <dd className="text-pretty text-muted-foreground">{p.what}</dd>
          </div>
        ))}
      </dl>
      {prompt.words.length === 0 ? null : (
        <div className="flex flex-col gap-1.5">
          <p className="text-muted-foreground text-xs">{controlsText("vocabularyWords")}</p>
          <p className="font-mono text-xs leading-relaxed [overflow-wrap:anywhere]">
            {prompt.words.map((w) => `{{ ${w} }}`).join("  ")}
          </p>
        </div>
      )}
    </div>
  );
}
