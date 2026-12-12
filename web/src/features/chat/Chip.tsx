import {
  type Catalog,
  type Chip,
  chipHint,
  chipName,
  chipSpoken,
  missingSkill,
  parseChips,
} from "@overlord/core/chat/chips";
import { useCatalog } from "@overlord/core/chat/useCatalog";
import { useSearch } from "@tanstack/react-router";
import { cn } from "cn";
import {
  FileIcon,
  FolderIcon,
  ListTodoIcon,
  type LucideIcon,
  SparklesIcon,
  SquareTerminalIcon,
  TriangleAlertIcon,
} from "lucide-react";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { TaskChip } from "./TaskText";

/**
 * A chip's look: its icon, the icon's colour, its fill, its edge, and its frame in the composer, where it can take no
 * padding (its label must sit where the textarea draws it): a halo of its fill, then its edge.
 */
type Tone = {
  readonly icon: LucideIcon;
  readonly ink: string;
  readonly fill: string;
  readonly edge: string;
  readonly frame: string;
};

const TONES = {
  command: {
    edge: "ring-border",
    fill: "bg-muted",
    frame: "shadow-[0_0_0_2px_var(--muted),0_0_0_3px_var(--border)]",
    icon: SquareTerminalIcon,
    ink: "text-muted-foreground",
  },
  file: {
    edge: "ring-border",
    fill: "bg-muted",
    frame: "shadow-[0_0_0_2px_var(--muted),0_0_0_3px_var(--border)]",
    icon: FileIcon,
    ink: "text-muted-foreground",
  },
  folder: {
    edge: "ring-border",
    fill: "bg-muted",
    frame: "shadow-[0_0_0_2px_var(--muted),0_0_0_3px_var(--border)]",
    icon: FolderIcon,
    ink: "text-muted-foreground",
  },
  missing: {
    edge: "ring-warn-border",
    fill: "bg-warn-soft",
    frame: "shadow-[0_0_0_2px_var(--warn-soft),0_0_0_3px_var(--warn-border)]",
    icon: TriangleAlertIcon,
    ink: "text-warn",
  },
  skill: {
    edge: "ring-info-border",
    fill: "bg-info-soft",
    frame: "shadow-[0_0_0_2px_var(--info-soft),0_0_0_3px_var(--info-border)]",
    icon: SparklesIcon,
    ink: "text-info",
  },
  task: {
    edge: "ring-accent-border",
    fill: "bg-accent",
    frame: "shadow-[0_0_0_2px_var(--accent),0_0_0_3px_var(--accent-border)]",
    icon: ListTodoIcon,
    ink: "text-accent-foreground",
  },
} as const satisfies Record<string, Tone>;

/** How `chip` looks, a skill the session does not have drawn as a warning, a folder (its path ends in `/`) as one. */
export function chipTone(chip: Chip, catalog: Catalog | null): Tone {
  if (missingSkill(chip, catalog)) {
    return TONES.missing;
  }
  return chip.kind === "file" && chip.path.endsWith("/") ? TONES.folder : TONES[chip.kind];
}

/**
 * One chip in a sent message: its icon and name, named for a screen reader by kind ("skill answer-minecraft"), its
 * description on hover or focus. A ticket is its link to its panel on the Sessions panel.
 */
function InlineChip({ catalog, chip }: { readonly catalog: Catalog | null; readonly chip: Chip }) {
  if (chip.kind === "task") {
    return <TaskChip task={chip.task} />;
  }
  const tone = chipTone(chip, catalog);
  const Icon = tone.icon;
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          // A button, so the keyboard reaches its description too; pressing it does nothing else.
          <button
            aria-label={chipSpoken(chip, catalog)}
            className={cn(
              "inline cursor-default rounded-md px-1.5 py-px text-foreground ring-1 ring-inset [box-decoration-break:clone] focus-visible:outline-2 focus-visible:outline-ring",
              tone.fill,
              tone.edge,
            )}
            type="button"
          />
        }
      >
        <Icon aria-hidden="true" className={cn("mr-1 inline size-3.5 align-[-0.15em]", tone.ink)} />
        {chipName(chip)}
      </TooltipTrigger>
      <TooltipContent>{chipHint(chip, catalog)}</TooltipContent>
    </Tooltip>
  );
}

/** `text` with each chip in it drawn, read against `catalog`. */
function Parts({ catalog, text }: { readonly catalog: Catalog | null; readonly text: string }) {
  return parseChips(text, catalog).map((part, index) =>
    "chip" in part ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: a part is its place in the message.
      <InlineChip catalog={catalog} chip={part.chip} key={index} />
    ) : (
      part.text
    ),
  );
}

/** Words that name a command: read against the session's commands, which say what each is and whether it exists. */
function SessionParts({
  session,
  skill,
  text,
}: {
  readonly session: string;
  readonly skill: string | undefined;
  readonly text: string;
}) {
  const { project } = useSearch({ strict: false });
  const catalog = useCatalog(session, project ?? "", project !== undefined);
  return (
    <>
      {skill === undefined ? null : (
        <>
          <InlineChip
            catalog={catalog}
            chip={{ command: `skill:${skill}`, kind: "skill", name: skill }}
          />
          {text === "" ? null : " "}
        </>
      )}
      <Parts catalog={catalog} text={text} />
    </>
  );
}

/**
 * A sent message's words with its special words drawn as chips: tickets, files, skills, and the command it opens
 * on. `skill`, the skill a `/skill:<name>` invoked (the agent keeps the words typed after it as the text), leads them. With
 * an `session`, skills and commands are looked up among its own, so each says what it does and an unknown skill says so;
 * the lookup is made only for words that may name one.
 */
export function ChipText({
  session,
  skill,
  text,
}: {
  readonly session?: string;
  readonly skill?: string | undefined;
  readonly text: string;
}) {
  if (session !== undefined && (skill !== undefined || text.includes("/"))) {
    return <SessionParts session={session} skill={skill} text={text} />;
  }
  return <Parts catalog={null} text={text} />;
}
