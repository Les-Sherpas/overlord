import type { BlockNameV1, BlockV1, PartV1 } from "@overlord/api/client/types.gen";
import { useDraft } from "@overlord/core/prompts/drafts";
import type { BlockDraft } from "@overlord/core/prompts/roles";
import { Callout } from "@/components/panel/Callout";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { blockFieldText } from "./BlockField.i18n";
import { DraftMoved, FIELD, type Readers, SharedPanel, useField } from "./partFields";

const BLOCK_LABEL = {
  body: "text",
  footer: "footer",
  header: "header",
} as const satisfies Record<BlockNameV1, string>;

/**
 * A header, a footer or a prose part's body: its text folded to a few lines, Edit, and its editor in place; text only
 * in a part Overlord writes.
 */
export function BlockField({
  project,
  part,
  name,
  block,
  readers,
  readOnly,
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly name: BlockNameV1;
  readonly block: BlockV1;
  readonly readers: Readers;
  readonly readOnly: boolean;
}) {
  const [typed, setTyped] = useDraft<BlockDraft>(part.id, `block:${name}`);
  const field = useField({ onSaved: () => setTyped(null), part, project, readers });
  const moved = typed !== null && typed.base.template !== block.template;
  const over = { revision: part.revision, template: block.template };
  const label = blockFieldText(BLOCK_LABEL[name]);
  const shipped = block.repoTemplate;
  if (readOnly && block.template.trim() === "") {
    return null;
  }
  return (
    <div className="flex flex-col gap-2 px-4 py-3">
      <div className="flex items-baseline gap-2">
        <span className="font-medium text-sm">{label}</span>
        {block.edited ? (
          <span className="text-2xs text-muted-foreground">{blockFieldText("edited")}</span>
        ) : null}
        {typed === null && !readOnly ? (
          <Button
            aria-label={blockFieldText("editLabel", {
              block: label.toLowerCase(),
              part: part.title,
            })}
            className="ml-auto"
            onClick={() => setTyped({ base: over, text: block.template })}
            size="sm"
            variant="outline"
          >
            {blockFieldText("edit")}
          </Button>
        ) : null}
      </div>
      {block.baseMoved ? (
        <Callout className="max-w-none" title={blockFieldText("shippedChanged")} tone="note">
          {blockFieldText("shippedChangedBody", { block: label.toLowerCase() })}
        </Callout>
      ) : null}
      {typed === null ? (
        block.template.trim() === "" ? (
          <p className="text-muted-foreground text-xs">{blockFieldText("empty")}</p>
        ) : (
          <p className="line-clamp-3 whitespace-pre-wrap font-mono text-muted-foreground text-xs leading-relaxed">
            {block.template.trim()}
          </p>
        )
      ) : (
        <>
          <Textarea
            aria-describedby={field.errorId}
            aria-label={blockFieldText("fieldLabel", {
              block: label.toLowerCase(),
              part: part.title,
            })}
            className={FIELD}
            onChange={(e) => setTyped({ ...typed, text: e.target.value })}
            spellCheck={false}
            value={typed.text}
          />
          {moved ? (
            <DraftMoved
              current={block.template}
              onDrop={() => setTyped(null)}
              onReapply={() => setTyped({ ...typed, base: over })}
            />
          ) : null}
          {field.problem}
          {typed.text === block.template ? null : <SharedPanel readers={readers} />}
          <div className="flex flex-wrap items-center gap-2">
            {block.edited && shipped !== null ? (
              <Button
                disabled={field.flow.busy}
                onClick={() => field.save({ block: name, op: "resetBlock" })}
                variant="ghost"
              >
                {blockFieldText("useShipped")}
              </Button>
            ) : null}
            <Button className="ml-auto" onClick={() => setTyped(null)} variant="outline">
              {blockFieldText("cancel")}
            </Button>
            <Button
              disabled={field.flow.busy || moved || typed.text === block.template}
              onClick={() =>
                field.saveDraft((now) =>
                  now[name]?.template === typed.base.template
                    ? { block: name, op: "setBlock", text: typed.text }
                    : null,
                )
              }
            >
              {blockFieldText("save")}
            </Button>
          </div>
        </>
      )}
      {field.dialog}
    </div>
  );
}
