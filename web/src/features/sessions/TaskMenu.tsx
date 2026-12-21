import type { AsideBody, AskJson, TableTicket } from "@overlord/api/client/types.gen";
import {
  abortSession,
  asideTicket,
  deallocateTicket,
  deleteTicket,
  steerSession,
} from "@overlord/api/sessions/actions";
import type { Act } from "@overlord/core/panel/actions";
import { usePanel } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { EllipsisIcon, ScrollTextIcon, SquareTerminalIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { useDockPromptsOrNull } from "@/features/dock/DockProvider";
import { useOpenTerminal } from "@/features/terminal/useOpenTerminal";

/**
 * An `aside`: one `[panel] <action> <slug>: …` notice to the main session, nothing written. `request` says what is asked
 * of whom ("the main session to pause fix-login"), for the done toast and a refusal's.
 */
function asideAct(args: {
  readonly project: string;
  readonly slug: string;
  readonly action: AsideBody["action"];
  readonly request: string;
  readonly text?: string | undefined;
}): Act {
  const { action, request, project, slug, text } = args;
  return {
    failed: `ask ${request}`,
    label: `asked ${request}`,
    run: () => asideTicket(project, slug, action, text),
  };
}

/** What acts on the session holding the task at once, past the main session: steer, abort its turn, take the task off. */
function DirectActions({
  session,
  ticket,
}: {
  readonly session: string;
  readonly ticket: TableTicket;
}) {
  const { vocab, prompt, project } = usePanel();
  const { slug, title } = ticket;
  const main = word(vocab, "main-session");
  const ticketWord = word(vocab, "ticket");
  return (
    <DropdownMenuGroup>
      <DropdownMenuLabel>Act now</DropdownMenuLabel>
      <DropdownMenuSub>
        <DropdownMenuSubTrigger>Steer {session} directly</DropdownMenuSubTrigger>
        <DropdownMenuSubContent className="min-w-48">
          <DropdownMenuItem
            onClick={() =>
              prompt({
                act: (v) => ({
                  failed: `steer ${session}`,
                  label: `steered ${session}`,
                  run: () => steerSession(project, session, v.text ?? ""),
                }),
                confirm: "Steer",
                description: `Straight into ${session}'s turn, past the ${main}.`,
                fields: [{ label: "Message", multiline: true, name: "text" }],
                title: `Steer ${session} (${title})`,
              })
            }
          >
            Send a message…
          </DropdownMenuItem>
          <DropdownMenuItem
            onClick={() =>
              prompt({
                act: () => ({
                  failed: `abort ${session}'s turn`,
                  label: `aborted ${session}'s turn`,
                  run: () => abortSession(project, session),
                }),
                confirm: "Abort turn",
                description: `${session} stops what it is doing right now, mid-step.`,
                fields: [],
                title: `Abort the turn of ${session} (${title})?`,
              })
            }
          >
            Abort its turn…
          </DropdownMenuItem>
        </DropdownMenuSubContent>
      </DropdownMenuSub>
      {ticket.closed !== null ? null : (
        <DropdownMenuItem
          onClick={() =>
            prompt({
              act: () => ({
                failed: `take ${slug} off ${session}`,
                label: `took ${slug} off ${session}`,
                run: () => deallocateTicket(project, slug),
              }),
              confirm: `Take it off ${session}`,
              description: `${session} lets go of it and the ${ticketWord} stays open with no ${word(vocab, "session")}.`,
              fields: [],
              title: `Take ${slug} off ${session}?`,
            })
          }
        >
          Take off {session}…
        </DropdownMenuItem>
      )}
    </DropdownMenuGroup>
  );
}

/** The submenu of what the table only asks the main session to do; every step asks first. */
function AskMainSubmenu({
  session,
  slug,
}: {
  readonly session: string | null;
  readonly slug: string;
}) {
  const { vocab, prompt, project } = usePanel();
  const main = word(vocab, "main-session");
  const nobody = `no ${word(vocab, "session")} holds this ${word(vocab, "ticket")}`;
  const confirmAside = (action: "close" | "delete" | "pause") =>
    prompt({
      act: () =>
        asideAct({
          action,
          project,
          request: `the ${main} to ${action} ${slug}`,
          slug,
        }),
      confirm: "Ask",
      description: `The ${main} gets the request and decides; nothing changes until it acts.`,
      fields: [],
      title: `Ask the ${main} to ${action} ${slug}?`,
    });
  return (
    <DropdownMenuSub>
      <DropdownMenuSubTrigger>Ask the {main} to…</DropdownMenuSubTrigger>
      <DropdownMenuSubContent className="min-w-40">
        <DropdownMenuGroup>
          <DropdownMenuItem
            disabled={session === null}
            onClick={() =>
              prompt({
                act: (v) =>
                  asideAct({
                    action: "steer",
                    project,
                    request: `the ${main} to steer ${slug}`,
                    slug,
                    text: v.text,
                  }),
                confirm: "Send",
                description: `The ${main} gets your words and steers ${session ?? nobody}.`,
                fields: [{ label: "What to tell", multiline: true, name: "text" }],
                title: `Ask the ${main} to steer ${slug}`,
              })
            }
          >
            Steer…
          </DropdownMenuItem>
          <DropdownMenuItem
            disabled={session === null}
            onClick={() =>
              prompt({
                act: (v) =>
                  asideAct({
                    action: "rename",
                    project,
                    request: `for a new title for ${slug}`,
                    slug,
                    text: v.title,
                  }),
                confirm: "Ask",
                description: `${session ?? nobody} is asked to retitle it; the panel writes no title.`,
                fields: [{ label: "New title", name: "title" }],
                title: `Ask for a new title for ${slug}`,
              })
            }
          >
            Rename…
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => confirmAside("pause")}>Pause…</DropdownMenuItem>
          <DropdownMenuItem onClick={() => confirmAside("close")}>Close…</DropdownMenuItem>
          <DropdownMenuItem onClick={() => confirmAside("delete")}>Delete…</DropdownMenuItem>
        </DropdownMenuGroup>
      </DropdownMenuSubContent>
    </DropdownMenuSub>
  );
}

/**
 * The task menu, the user's own terminal in the ticket's worktree, then at most three direct verbs while a session holds the task: steer the session (a message,
 * or abort its turn, one level down), take the task off it, and Delete last, apart. What the table only asks the
 * main session to do sits in one labelled submenu, "Ask the main session to…", so no two rows of the top read alike.
 * Every step that cannot be taken back, and every request to the main session, asks first.
 */
export function TaskMenu({
  ticket,
  asks,
}: {
  readonly ticket: TableTicket;
  readonly asks: readonly AskJson[];
}) {
  const { vocab, prompt, project, openAsk } = usePanel();
  const { slug, session } = ticket;
  const pending = asks.filter((a) => a.session === session);
  const oldest = pending[0];
  const ticketWord = word(vocab, "ticket");
  const openTerminal = useOpenTerminal(project);
  const prompts = useDockPromptsOrNull();
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            aria-label={`Actions for ${slug}`}
            className="pointer-coarse:size-11"
            size="control"
            iconOnly
            variant="ghost"
          >
            <EllipsisIcon />
          </Button>
        }
      />
      <DropdownMenuContent align="end" className="min-w-56">
        {oldest === undefined ? null : (
          <>
            <DropdownMenuItem onClick={() => openAsk(oldest)}>
              Open {session}'s {pending.length === 1 ? "ask" : `oldest ask (${pending.length})`}
            </DropdownMenuItem>
            <DropdownMenuSeparator />
          </>
        )}
        <DropdownMenuItem onClick={() => void openTerminal({ ticket: slug })}>
          <SquareTerminalIcon aria-hidden="true" />
          Open a terminal here
        </DropdownMenuItem>
        {session === null || prompts === null ? null : (
          <DropdownMenuItem onClick={() => prompts.open(session)}>
            <ScrollTextIcon aria-hidden="true" />
            {session}'s system prompt
          </DropdownMenuItem>
        )}
        <DropdownMenuSeparator />
        {session === null ? null : (
          <>
            <DirectActions session={session} ticket={ticket} />
            <DropdownMenuSeparator />
          </>
        )}
        <AskMainSubmenu session={session} slug={slug} />
        <DropdownMenuSeparator />
        <DropdownMenuItem
          onClick={() =>
            prompt({
              act: () => ({
                failed: `delete ${slug}`,
                label: `deleted ${slug}`,
                run: () => deleteTicket(project, slug),
              }),
              confirm: "Delete",
              description:
                session === null
                  ? "Its row and history go; this cannot be undone."
                  : `${session} is working on it: it will be stopped and released.`,
              fields: [],
              title: `Delete ${ticketWord} ${slug}?`,
            })
          }
          variant="destructive"
        >
          Delete now…
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
