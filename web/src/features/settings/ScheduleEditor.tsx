/**
 * One schedule's editor, in a dialog: a builder and the raw expression as two views of one text, then what the text
 * means: a sentence, and the next fire times on the daemon's clock. Save writes the text through the schedule's own
 * row (overlordd reschedules at once); an invalid text cannot be saved and says why beside the field. Enter saves,
 * Escape and Cancel close without writing.
 */

import type { SettingRow } from "@overlord/api/client/types.gen";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { formatRun, SCHEDULE_ZONE } from "@overlord/core/schedules/cron";
import {
  type EditorTab,
  type ScheduleEditorState,
  useScheduleEditor,
} from "@overlord/core/schedules/useCronEditor";
import { description } from "@overlord/core/settings/rows";
import { capitalise } from "@overlord/core/text";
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
import { Input } from "@/components/ui/input";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { isOneOf } from "@/lib/oneOf";
import { ScheduleBuilder } from "./ScheduleBuilder";
import { scheduleEditorText } from "./ScheduleEditor.i18n";

const EDITOR_TABS: readonly EditorTab[] = ["builder", "advanced"];

function EditorBody({
  row,
  project,
  onClose,
}: {
  readonly row: SettingRow;
  readonly project: string;
  readonly onClose: () => void;
}) {
  const now = useNowEvery(AGE_STEP_MS);
  const editor = useScheduleEditor({ now, onSaved: onClose, project, row });
  const errorId = useId();
  const canSave = editor.error === null && editor.changed && !editor.saving;
  const textId = `${errorId}-text`;
  const hintId = `${errorId}-hint`;
  return (
    <form
      className="flex flex-col gap-4"
      noValidate={false}
      onSubmit={(e) => {
        e.preventDefault();
        if (canSave && e.currentTarget.reportValidity()) {
          editor.save();
        }
      }}
    >
      <DialogHeader>
        <DialogTitle>
          {scheduleEditorText.rich("title", {
            name: () => <span className="font-mono text-(length:--text-sm)">{row.label}</span>,
          })}
        </DialogTitle>
        <DialogDescription>
          {scheduleEditorText("description", {
            description: description(row),
            zone: SCHEDULE_ZONE,
          })}
        </DialogDescription>
      </DialogHeader>
      <Tabs
        onValueChange={(tab) => (isOneOf(EDITOR_TABS, tab) ? editor.setTab(tab) : undefined)}
        value={editor.tab}
      >
        <TabsList>
          <TabsTrigger value="builder">{scheduleEditorText("guided")}</TabsTrigger>
          <TabsTrigger value="advanced">{scheduleEditorText("advanced")}</TabsTrigger>
        </TabsList>
        <TabsContent className="pt-2" value="builder">
          <ScheduleBuilder editor={editor} />
        </TabsContent>
        <TabsContent className="flex flex-col gap-1.5 pt-2" value="advanced">
          <label className="text-muted-foreground text-xs" htmlFor={textId}>
            {scheduleEditorText("cronExpression")}
          </label>
          <Input
            aria-describedby={hintId}
            aria-invalid={editor.error !== null}
            autoCapitalize="none"
            autoComplete="off"
            autoCorrect="off"
            className="font-mono"
            id={textId}
            onChange={(e) => editor.setText(e.target.value)}
            spellCheck={false}
            value={editor.text}
          />
          <p className="text-muted-foreground text-xs" id={hintId}>
            {scheduleEditorText("hint")}
          </p>
        </TabsContent>
      </Tabs>
      <Summary editor={editor} />
      {editor.saveError === undefined ? null : (
        <Callout title={scheduleEditorText("notSaved")} tone="fault">
          {editor.saveError}
        </Callout>
      )}
      <DialogFooter>
        <Button onClick={onClose} type="button" variant="outline">
          {scheduleEditorText("cancel")}
        </Button>
        <Button disabled={!canSave} type="submit">
          {scheduleEditorText(editor.saving ? "saving" : "save")}
        </Button>
      </DialogFooter>
    </form>
  );
}

/** What the text means: its sentence, or why it is refused, and when it fires next. */
function Summary({ editor }: { readonly editor: ScheduleEditorState }) {
  const now = useNowEvery(AGE_STEP_MS);
  return (
    <section
      aria-label={scheduleEditorText("meaning")}
      className="flex flex-col gap-2 rounded-lg border bg-muted/40 p-3"
    >
      <p
        aria-live="polite"
        className="font-medium text-sm [overflow-wrap:break-word]"
        role="status"
      >
        {editor.error ?? editor.sentence ?? editor.text}
      </p>
      {editor.error === null ? (
        <>
          <h3 className="font-medium text-muted-foreground text-xs">
            {scheduleEditorText("nextRuns")}
          </h3>
          {editor.never ? (
            <p className="text-muted-foreground text-sm">{scheduleEditorText("never")}</p>
          ) : (
            <ol className="gap-x-6 text-sm tabular-nums sm:columns-2">
              {editor.runs.map((run) => (
                <li key={run}>{capitalise(formatRun(run, now))}</li>
              ))}
            </ol>
          )}
        </>
      ) : null}
    </section>
  );
}

export function ScheduleEditor({
  row,
  project,
  open,
  onOpenChange,
}: {
  readonly row: SettingRow;
  readonly project: string;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog onOpenChange={onOpenChange} open={open}>
      <DialogContent className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-[34rem]">
        <EditorBody onClose={() => onOpenChange(false)} project={project} row={row} />
      </DialogContent>
    </Dialog>
  );
}
