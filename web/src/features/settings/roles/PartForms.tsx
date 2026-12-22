/**
 * The two ways a shared part is made: promoting rules or a block of a role's own part (previewed, then confirmed for
 * the roles it reaches), or an empty one from the Shared group (it changes no text, so it is created at once).
 * Both forms name the part (id, title) and the roles reading it, each right before its own parts or last.
 */
import type { PositionV1, Profile, RoleV1, RuledBlockV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useCreatePart, useFreshRoles, usePart } from "@overlord/api/prompts/roles";
import { DraftsContext } from "@overlord/core/prompts/drafts";
import { usePromptAttempt } from "@overlord/core/prompts/promptSave";
import { promoteWords, roleName, roleNames } from "@overlord/core/prompts/roles";
import {
  partIdProblem,
  type SharedPlace,
  sharedPositions,
} from "@overlord/core/prompts/sharedParts";
import { useContext, useId, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import { Callout } from "@/components/molecules/Callout";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/molecules/Dialog";
import { useChangeFlow } from "./ChangeFlow";

const CHOICE =
  "flex items-start gap-2 rounded-md px-1 py-1 text-sm hover:bg-muted pointer-coarse:min-h-11";
const MARK = "mt-0.5 size-4 shrink-0 accent-primary";

/** A new shared part as its form holds it while typed. */
type Naming = {
  readonly id: string;
  readonly title: string;
  readonly roles: readonly Profile[];
  readonly place: SharedPlace;
};

/** The id, the title, the roles reading it and where: what both forms ask. */
function NamingFields({
  naming,
  setNaming,
  roles,
  taken,
}: {
  readonly naming: Naming;
  readonly setNaming: (n: Naming) => void;
  readonly roles: readonly RoleV1[];
  readonly taken: readonly string[];
}) {
  const idField = useId();
  const titleField = useId();
  const idProblem = partIdProblem(naming.id, taken);
  const touched = naming.id !== "";
  return (
    <>
      <div className="flex flex-col gap-1 text-xs">
        <label className="text-muted-foreground" htmlFor={titleField}>
          Title, as the roles' stacks name it
        </label>
        <Input
          id={titleField}
          onChange={(e) => setNaming({ ...naming, title: e.target.value })}
          value={naming.title}
        />
      </div>
      <div className="flex flex-col gap-1 text-xs">
        <label className="text-muted-foreground" htmlFor={idField}>
          Id: lowercase words joined by dashes
        </label>
        <Input
          aria-describedby={touched && idProblem !== null ? `${idField}-problem` : undefined}
          aria-invalid={touched && idProblem !== null}
          className="max-w-xs font-mono"
          id={idField}
          onChange={(e) => setNaming({ ...naming, id: e.target.value })}
          value={naming.id}
        />
        {touched && idProblem !== null ? (
          <span className="text-muted-foreground" id={`${idField}-problem`}>
            {idProblem}
          </span>
        ) : null}
      </div>
      <fieldset className="flex flex-col gap-0.5">
        <legend className="mb-1 text-muted-foreground text-xs">Read by</legend>
        {roles.map((r) => (
          <label className={CHOICE} key={r.role}>
            <input
              checked={naming.roles.includes(r.role)}
              className={MARK}
              onChange={(e) =>
                setNaming({
                  ...naming,
                  roles: e.target.checked
                    ? [...naming.roles, r.role]
                    : naming.roles.filter((x) => x !== r.role),
                })
              }
              type="checkbox"
            />
            {roleName(r)}
          </label>
        ))}
      </fieldset>
      <fieldset className="flex flex-col gap-0.5">
        <legend className="mb-1 text-muted-foreground text-xs">Where each role reads it</legend>
        <label className={CHOICE}>
          <input
            checked={naming.place === "beforeOwn"}
            className={MARK}
            name={`${idField}-place`}
            onChange={() => setNaming({ ...naming, place: "beforeOwn" })}
            type="radio"
          />
          Right before the role's own parts
        </label>
        <label className={CHOICE}>
          <input
            checked={naming.place === "last"}
            className={MARK}
            name={`${idField}-place`}
            onChange={() => setNaming({ ...naming, place: "last" })}
            type="radio"
          />
          Last, after the role's own parts
        </label>
      </fieldset>
    </>
  );
}

/** Whether a naming can be sent: an id free and given, a title. */
function namingReady(naming: Naming, taken: readonly string[]): boolean {
  return partIdProblem(naming.id, taken) === null && naming.title.trim() !== "";
}

/** Reads placement from the latest stacks, but never continues a dismissed form. */
function useSharedRoles(project: string) {
  const stacks = useFreshRoles(project);
  const attempt = usePromptAttempt();
  const withPositions = async (naming: Naming, proceed: (positions: PositionV1[]) => void) => {
    const active = attempt.begin();
    let now: readonly RoleV1[];
    try {
      now = (await stacks.mutateAsync()).roles;
    } catch {
      // The form shows the read error.
      return;
    }
    if (active()) {
      proceed(sharedPositions(now, naming.roles, naming.place));
    }
  };
  return {
    busy: stacks.isPending,
    error: stacks.error,
    reset: () => {
      attempt.cancel();
      stacks.reset();
    },
    withPositions,
  };
}

/**
 * Make shared, on a role's own ruled part: pick its rules (or its header or footer) to move into a new shared part,
 * name it and pick who reads it. Preview leads to the confirm; Cancel there comes back to the form.
 */
export function PromoteControl({
  project,
  part,
  role,
  roles,
  taken,
}: {
  readonly project: string;
  /** The role's own part the rules move from. */
  readonly part: { readonly id: string; readonly title: string };
  readonly role: Profile;
  readonly roles: readonly RoleV1[];
  /** Every part id the workspace has. */
  readonly taken: readonly string[];
}) {
  const [open, setOpen] = useState(false);
  const [picked, setPicked] = useState<readonly string[]>([]);
  const [block, setBlock] = useState<RuledBlockV1 | null>(null);
  const [naming, setNaming] = useState<Naming>({
    id: "",
    place: "beforeOwn",
    roles: [role],
    title: "",
  });
  const stacks = useSharedRoles(project);
  const titles = roleNames(roles);
  const reset = () => {
    setOpen(false);
    setPicked([]);
    setBlock(null);
    setNaming({ id: "", place: "beforeOwn", roles: [role], title: "" });
    stacks.reset();
  };
  const drafts = useContext(DraftsContext);
  const flow = useChangeFlow({
    onSaved: () => {
      // What moved into the new part leaves no draft behind in this one, a shipped rule left here switched off too.
      for (const id of picked) {
        drafts?.set(part.id, `rule:${id}`, undefined);
      }
      if (block !== null) {
        drafts?.set(part.id, `block:${block}`, undefined);
      }
      reset();
    },
    project,
    titles,
  });
  const dismiss = () => {
    flow.cancel();
    reset();
  };
  const read = usePart(project, part.id, open);
  const text = read.data;
  const rules = text?.rules.filter((r) => r.generated === null) ?? [];
  const blocks = (["header", "footer"] as const).filter(
    (b) => (text?.[b]?.template.trim() ?? "") !== "",
  );
  const ready =
    namingReady(naming, taken) && naming.roles.length > 0 && (picked.length > 0 || block !== null);
  const preview = () =>
    stacks.withPositions(naming, (at) => {
      const title = naming.title.trim();
      flow.start(
        {
          change: {
            id: naming.id.trim(),
            op: "promote",
            roles: at,
            title,
            ...(picked.length === 0 ? {} : { rules: [...picked] }),
            ...(block === null ? {} : { block }),
          },
          on: "part",
          part: part.id,
        },
        () => promoteWords(title, at.length),
      );
    });
  return (
    <>
      <Button onClick={() => setOpen(true)} size="dense" variant="outline">
        Make shared…
      </Button>
      <Dialog onOpenChange={(o) => (o ? null : dismiss())} open={open && flow.pending === null}>
        <DialogContent className="flex max-h-[min(92dvh,48rem)] flex-col sm:max-w-[min(40rem,calc(100%-2rem))]">
          <DialogHeader>
            <DialogTitle>Make part of “{part.title}” shared</DialogTitle>
            <DialogDescription>
              The rules picked move into a new shared part that every role picked reads. A shipped
              rule is copied and switched off here; one of yours moves.
            </DialogDescription>
          </DialogHeader>
          <div className="flex min-h-0 flex-col gap-3 overflow-y-auto">
            {text === undefined ? (
              <p className="text-muted-foreground text-sm">
                {read.isError ? `Not read: ${messageOf(read.error)}` : "Reading the part…"}
              </p>
            ) : (
              <fieldset className="flex flex-col gap-0.5">
                <legend className="mb-1 text-muted-foreground text-xs">What moves</legend>
                {rules.map((r) => (
                  <label className={CHOICE} key={r.id}>
                    <input
                      checked={picked.includes(r.id)}
                      className={MARK}
                      onChange={(e) =>
                        setPicked(
                          e.target.checked ? [...picked, r.id] : picked.filter((x) => x !== r.id),
                        )
                      }
                      type="checkbox"
                    />
                    <span className="font-mono">{r.id}</span>
                  </label>
                ))}
                {blocks.map((b) => (
                  <label className={CHOICE} key={b}>
                    <input
                      checked={block === b}
                      className={MARK}
                      onChange={(e) => setBlock(e.target.checked ? b : null)}
                      type="checkbox"
                    />
                    Its {b}
                  </label>
                ))}
              </fieldset>
            )}
            <NamingFields naming={naming} roles={roles} setNaming={setNaming} taken={taken} />
            {stacks.error !== null ? (
              <Callout className="max-w-none" title="Not previewed" tone="fault">
                {messageOf(stacks.error)}
              </Callout>
            ) : null}
            {flow.problem}
          </div>
          <DialogFooter>
            <Button onClick={dismiss} variant="outline">
              Cancel
            </Button>
            <Button disabled={!ready || flow.busy || stacks.busy} onClick={preview}>
              Preview
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      {flow.dialog}
    </>
  );
}

/**
 * New shared part, in the Shared group: an empty part (rules or prose) read by the roles picked. It changes no text
 * until it is written, so it is created at once; `onMade` opens its page.
 */
export function NewSharedPart({
  project,
  roles,
  taken,
  onMade,
}: {
  readonly project: string;
  readonly roles: readonly RoleV1[];
  readonly taken: readonly string[];
  readonly onMade: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [prose, setProse] = useState(false);
  const [naming, setNaming] = useState<Naming>({
    id: "",
    place: "beforeOwn",
    roles: [],
    title: "",
  });
  const create = useCreatePart(project);
  const stacks = useSharedRoles(project);
  const close = () => {
    setOpen(false);
    setProse(false);
    setNaming({ id: "", place: "beforeOwn", roles: [], title: "" });
    create.reset();
    stacks.reset();
  };
  const kindField = useId();
  return (
    <>
      <Button className="justify-start" onClick={() => setOpen(true)} size="dense" variant="ghost">
        New shared part
      </Button>
      <Dialog
        onOpenChange={(o) => {
          if (!o && !create.isPending) {
            close();
          }
        }}
        open={open}
      >
        <DialogContent
          className="flex max-h-[min(92dvh,48rem)] flex-col sm:max-w-[min(40rem,calc(100%-2rem))]"
          showCloseButton={!create.isPending}
        >
          <DialogHeader>
            <DialogTitle>New shared part</DialogTitle>
            <DialogDescription>
              An empty part: the roles picked read it once it has text.
            </DialogDescription>
          </DialogHeader>
          <div className="flex min-h-0 flex-col gap-3 overflow-y-auto">
            <NamingFields naming={naming} roles={roles} setNaming={setNaming} taken={taken} />
            <fieldset className="flex flex-col gap-0.5">
              <legend className="mb-1 text-muted-foreground text-xs">It holds</legend>
              <label className={CHOICE}>
                <input
                  checked={!prose}
                  className={MARK}
                  name={kindField}
                  onChange={() => setProse(false)}
                  type="radio"
                />
                Rules, each with an id other rules can cite
              </label>
              <label className={CHOICE}>
                <input
                  checked={prose}
                  className={MARK}
                  name={kindField}
                  onChange={() => setProse(true)}
                  type="radio"
                />
                Prose, one text
              </label>
            </fieldset>
            {create.isError || stacks.error !== null ? (
              <Callout className="max-w-none" title="Not created" tone="fault">
                {messageOf(create.error ?? stacks.error)}
              </Callout>
            ) : null}
          </div>
          <DialogFooter>
            <Button disabled={create.isPending} onClick={close} variant="outline">
              Cancel
            </Button>
            <Button
              disabled={!namingReady(naming, taken) || create.isPending || stacks.busy}
              onClick={() =>
                stacks.withPositions(naming, (roles) => {
                  create.mutate(
                    {
                      id: naming.id.trim(),
                      kind: prose ? "prose" : "ruled",
                      roles,
                      title: naming.title.trim(),
                    },
                    {
                      onSuccess: (made) => {
                        close();
                        onMade(made.part);
                      },
                    },
                  );
                })
              }
            >
              Create
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
