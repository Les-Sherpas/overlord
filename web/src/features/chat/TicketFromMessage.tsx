import { messageOf } from "@overlord/api/errors";
import { useTicketFromMessage } from "@overlord/core/chat/useTicketFromMessage";
import { vocabQuery, word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { GitBranchPlusIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/molecules/Dialog";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { TaskLink } from "./TaskLink";

/** The ticket title's limit the daemon enforces. */
const TITLE_MAX = 60;

type TicketProfile = "worker" | "documentalist";

/** The message's first non-empty line, cut to the title's limit. */
export function titleOf(text: string): string {
  const line = text.split("\n").find((l) => l.trim() !== "") ?? "";
  return Array.from(line.trim()).slice(0, TITLE_MAX).join("");
}

/**
 * A message's "Spin off as ticket" button: opens a dialog that starts a new ticket (and its session) seeded with the
 * message and where it came from. Drawn only in the dock's workspace; hidden until the message is hovered, as the cite
 * button is.
 */
export function TicketFromMessageButton(props: Omit<ButtonProps, "project">) {
  const dock = useDockOrNull();
  return dock === null ? null : <SpinOffButton {...props} project={dock.project} />;
}

type ButtonProps = {
  readonly session: string;
  readonly entryKey: string;
  readonly author: string;
  readonly at: number | null;
  readonly text: string;
  readonly className?: string | undefined;
  readonly project: string;
};

function SpinOffButton({ session, entryKey, author, at, text, className, project }: ButtonProps) {
  const [open, setOpen] = useState(false);
  const vocab = useQuery({ ...vocabQuery(project), enabled: false }).data;
  const ticket = word(vocab ?? {}, "ticket");
  const spinOff = `Spin off as ${ticket}`;
  return (
    <>
      <Button
        aria-label={spinOff}
        className={cn(
          "opacity-0 group-focus-within/msg:opacity-100 group-hover/msg:opacity-100 pointer-coarse:hidden",
          className,
        )}
        onClick={() => setOpen(true)}
        size="inline"
        iconOnly
        title={spinOff}
        variant="outline"
      >
        <GitBranchPlusIcon />
      </Button>
      {open ? (
        <TicketFromMessageDialog
          at={at}
          author={author}
          entryKey={entryKey}
          onClose={() => setOpen(false)}
          project={project}
          session={session}
          text={text}
          ticket={ticket}
        />
      ) : null}
    </>
  );
}

function TicketFromMessageDialog({
  session,
  entryKey,
  author,
  at,
  text,
  project,
  ticket,
  onClose,
}: {
  readonly session: string;
  readonly entryKey: string;
  readonly author: string;
  readonly at: number | null;
  readonly text: string;
  readonly project: string;
  readonly ticket: string;
  readonly onClose: () => void;
}) {
  const [title, setTitle] = useState(() => titleOf(text));
  const [slug, setSlug] = useState("");
  const [profile, setProfile] = useState<TicketProfile>("worker");
  const start = useTicketFromMessage(project, session);
  const started = start.data?.subject;
  return (
    <Dialog onOpenChange={(next) => (next ? undefined : onClose())} open>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Spin off as {ticket}</DialogTitle>
          <DialogDescription>
            A new {ticket} and session start from this message, with where it came from.
          </DialogDescription>
        </DialogHeader>
        {started === undefined ? (
          <form
            className="flex flex-col gap-3"
            id="ticket-from-message"
            onSubmit={(e) => {
              e.preventDefault();
              start.mutate({
                author,
                entry_key: entryKey,
                profile,
                ...(at === null ? {} : { said_ts: at }),
                text,
                title,
                ...(slug.trim() === "" ? {} : { slug: slug.trim() }),
              });
            }}
          >
            <div className="flex flex-col gap-1 text-sm">
              <label htmlFor="ticket-from-message-title">Title</label>
              <Input
                id="ticket-from-message-title"
                maxLength={TITLE_MAX}
                onChange={(e) => setTitle(e.target.value)}
                value={title}
              />
            </div>
            <div className="flex flex-col gap-1 text-sm">
              <label htmlFor="ticket-from-message-slug">Slug (optional)</label>
              <Input
                id="ticket-from-message-slug"
                onChange={(e) => setSlug(e.target.value)}
                placeholder="derived from the title"
                value={slug}
              />
            </div>
            <fieldset className="flex gap-4 text-sm">
              <legend className="sr-only">Profile</legend>
              {(["worker", "documentalist"] as const).map((p) => (
                <label className="flex items-center gap-1.5" key={p}>
                  <input
                    checked={profile === p}
                    name="profile"
                    onChange={() => setProfile(p)}
                    type="radio"
                    value={p}
                  />
                  {p}
                </label>
              ))}
            </fieldset>
            <blockquote
              aria-label="Message"
              className="max-h-40 overflow-y-auto whitespace-pre-wrap border-l-2 pl-3 text-sm text-muted-foreground"
            >
              {text}
            </blockquote>
            {start.isError ? (
              <p className="text-sm text-destructive" role="alert">
                {messageOf(start.error)}
              </p>
            ) : null}
          </form>
        ) : (
          <p className="text-sm">
            Started <TaskLink project={project} task={started} />
          </p>
        )}
        <DialogFooter>
          <Button onClick={onClose} variant="outline">
            {started === undefined ? "Cancel" : "Close"}
          </Button>
          {started === undefined ? (
            <Button
              disabled={start.isPending || title.trim() === ""}
              form="ticket-from-message"
              type="submit"
            >
              Start {ticket}
            </Button>
          ) : null}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
