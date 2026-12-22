import type { BlockNameV1, BlockV1, PartV1 } from "@overlord/api/client/types.gen";
import type { BlockDraft } from "@overlord/core/prompts/roles";
import { Button } from "@/components/atoms/Button";
import { Textarea } from "@/components/atoms/Textarea";
import { Callout } from "@/components/molecules/Callout";
import { DraftMoved, FIELD, type Readers, SharedPanel, useDraftField } from "./partFields";

const BLOCK_LABEL: Readonly<Record<BlockNameV1, string>> = {
  body: "Text",
  footer: "Footer",
  header: "Header",
};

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
  const {
    draft: typed,
    editor: field,
    setDraft: setTyped,
  } = useDraftField<BlockDraft>({
    field: `block:${name}`,
    part,
    project,
    readers,
    rebase: (current, submitted, written, change) =>
      change.on === "part" &&
      change.change.op === "setBlock" &&
      current.base.revision === submitted.base.revision &&
      current.base.template === submitted.base.template
        ? { ...current, base: { revision: written.revision, template: change.change.text } }
        : current,
  });
  const moved = typed !== null && typed.base.template !== block.template;
  const over = { revision: part.revision, template: block.template };
  const label = BLOCK_LABEL[name];
  const shipped = block.repoTemplate;
  if (readOnly && block.template.trim() === "") {
    return null;
  }
  return (
    <div className="flex flex-col gap-2 px-4 py-3">
      <div className="flex items-baseline gap-2">
        <span className="font-medium text-sm">{label}</span>
        {block.edited ? <span className="text-2xs text-muted-foreground">edited</span> : null}
        {typed === null && !readOnly ? (
          <Button
            aria-label={`Edit the ${label.toLowerCase()} of ${part.title}`}
            className="ml-auto"
            onClick={() => setTyped({ base: over, text: block.template })}
            size="dense"
            variant="outline"
          >
            Edit
          </Button>
        ) : null}
      </div>
      {block.baseMoved ? (
        <Callout className="max-w-none" title="The shipped text changed" tone="note">
          This {label.toLowerCase()} was edited here before the shipped text changed under it.
          Compare them, then save again or use the shipped text.
        </Callout>
      ) : null}
      {typed === null ? (
        block.template.trim() === "" ? (
          <p className="text-muted-foreground text-xs">Empty</p>
        ) : (
          <p className="line-clamp-3 whitespace-pre-wrap font-mono text-muted-foreground text-xs leading-relaxed">
            {block.template.trim()}
          </p>
        )
      ) : (
        <>
          <Textarea
            aria-describedby={field.errorId}
            aria-label={`${part.title}: ${label.toLowerCase()}`}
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
                Use the shipped text
              </Button>
            ) : null}
            <Button className="ml-auto" onClick={() => setTyped(null)} variant="outline">
              Cancel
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
              Save
            </Button>
          </div>
        </>
      )}
      {field.dialog}
    </div>
  );
}
