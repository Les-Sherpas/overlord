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
import { Button } from "@/components/ui/button";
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
} from "@/components/ui/dropdown-menu";
import { useDockPromptsOrNull } from "@/features/dock/DockProvider";
import { useOpenTerminal } from "@/features/terminal/useOpenTerminal";
import { taskMenuText } from "./TaskMenu.i18n";

/**
 * An `aside`: one `[panel] <action> <slug>: …` notice to the main session, nothing written. `failed` and `label` say what
 * is asked of whom ("asked the main session to pause fix-login"), for a refusal's toast and the done toast.
 */
function asideAct(args: {
  readonly project: string;
  readonly slug: string;
  readonly action: AsideBody["action"];
  readonly failed: string;
  readonly label: string;
  readonly text?: string | undefined;
}): Act {
  const { action, failed, label, project, slug, text } = args;
  return { failed, label, run: () => asideTicket(project, slug, action, text) };
}

/** The texts of a request to the main session to pause, close or delete a ticket. */
function asideTexts(action: "close" | "delete" | "pause", params: { main: string; slug: string }) {
  switch (action) {
    case "close":
      return {
        failed: taskMenuText("askCloseFailed", params),
        label: taskMenuText("askCloseLabel", params),
        title: taskMenuText("askCloseTitle", params),
      };
    case "delete":
      return {
        failed: taskMenuText("askDeleteFailed", params),
        label: taskMenuText("askDeleteLabel", params),
        title: taskMenuText("askDeleteTitle", params),
      };
    case "pause":
      return {
        failed: taskMenuText("askPauseFailed", params),
        label: taskMenuText("askPauseLabel", params),
        title: taskMenuText("askPauseTitle", params),
      };
  }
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
      <DropdownMenuLabel>{taskMenuText("actNow")}</DropdownMenuLabel>
      <DropdownMenuSub>
        <DropdownMenuSubTrigger>
          {taskMenuText("steerDirectly", { session })}
        </DropdownMenuSubTrigger>
        <DropdownMenuSubContent className="min-w-48">
          <DropdownMenuItem
            onClick={() =>
              prompt({
                act: (v) => ({
                  failed: taskMenuText("steerFailed", { session }),
                  label: taskMenuText("steerLabel", { session }),
                  run: () => steerSession(project, session, v.text ?? ""),
                }),
                confirm: taskMenuText("steer"),
                description: taskMenuText("steerDescription", { main, session }),
                fields: [{ label: taskMenuText("message"), multiline: true, name: "text" }],
                title: taskMenuText("steerTitle", { session, title }),
              })
            }
          >
            {taskMenuText("sendMessage")}
          </DropdownMenuItem>
          <DropdownMenuItem
            onClick={() =>
              prompt({
                act: () => ({
                  failed: taskMenuText("abortFailed", { session }),
                  label: taskMenuText("abortLabel", { session }),
                  run: () => abortSession(project, session),
                }),
                confirm: taskMenuText("abortConfirm"),
                description: taskMenuText("abortDescription", { session }),
                fields: [],
                title: taskMenuText("abortTitle", { session, title }),
              })
            }
          >
            {taskMenuText("abortItem")}
          </DropdownMenuItem>
        </DropdownMenuSubContent>
      </DropdownMenuSub>
      {ticket.closed !== null ? null : (
        <DropdownMenuItem
          onClick={() =>
            prompt({
              act: () => ({
                failed: taskMenuText("takeOffFailed", { session, slug }),
                label: taskMenuText("takeOffLabel", { session, slug }),
                run: () => deallocateTicket(project, slug),
              }),
              confirm: taskMenuText("takeOffConfirm", { session }),
              description: taskMenuText("takeOffDescription", {
                session,
                sessionWord: word(vocab, "session"),
                ticket: ticketWord,
              }),
              fields: [],
              title: taskMenuText("takeOffTitle", { session, slug }),
            })
          }
        >
          {taskMenuText("takeOffItem", { session })}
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
  const nobody = taskMenuText("nobody", {
    session: word(vocab, "session"),
    ticket: word(vocab, "ticket"),
  });
  const confirmAside = (action: "close" | "delete" | "pause") => {
    const texts = asideTexts(action, { main, slug });
    prompt({
      act: () => asideAct({ action, failed: texts.failed, label: texts.label, project, slug }),
      confirm: taskMenuText("ask"),
      description: taskMenuText("askDescription", { main }),
      fields: [],
      title: texts.title,
    });
  };
  return (
    <DropdownMenuSub>
      <DropdownMenuSubTrigger>{taskMenuText("askMain", { main })}</DropdownMenuSubTrigger>
      <DropdownMenuSubContent className="min-w-40">
        <DropdownMenuGroup>
          <DropdownMenuItem
            disabled={session === null}
            onClick={() =>
              prompt({
                act: (v) =>
                  asideAct({
                    action: "steer",
                    failed: taskMenuText("steerMainFailed", { main, slug }),
                    label: taskMenuText("steerMainLabel", { main, slug }),
                    project,
                    slug,
                    text: v.text,
                  }),
                confirm: taskMenuText("send"),
                description: taskMenuText("steerMainDescription", { main, who: session ?? nobody }),
                fields: [{ label: taskMenuText("whatToTell"), multiline: true, name: "text" }],
                title: taskMenuText("steerMainTitle", { main, slug }),
              })
            }
          >
            {taskMenuText("steerItem")}
          </DropdownMenuItem>
          <DropdownMenuItem
            disabled={session === null}
            onClick={() =>
              prompt({
                act: (v) =>
                  asideAct({
                    action: "rename",
                    failed: taskMenuText("renameFailed", { slug }),
                    label: taskMenuText("renameLabel", { slug }),
                    project,
                    slug,
                    text: v.title,
                  }),
                confirm: taskMenuText("ask"),
                description: taskMenuText("renameDescription", { who: session ?? nobody }),
                fields: [{ label: taskMenuText("newTitle"), name: "title" }],
                title: taskMenuText("renameTitle", { slug }),
              })
            }
          >
            {taskMenuText("rename")}
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => confirmAside("pause")}>
            {taskMenuText("askPause")}
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => confirmAside("close")}>
            {taskMenuText("askClose")}
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => confirmAside("delete")}>
            {taskMenuText("askDelete")}
          </DropdownMenuItem>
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
  const { vocab, prompt, project, answer } = usePanel();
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
            aria-label={taskMenuText("actionsFor", { slug })}
            className="pointer-coarse:size-11"
            size="icon"
            variant="ghost"
          >
            <EllipsisIcon />
          </Button>
        }
      />
      <DropdownMenuContent align="end" className="min-w-56">
        {oldest === undefined ? null : (
          <>
            <DropdownMenuItem onClick={() => answer(oldest)}>
              {pending.length === 1
                ? taskMenuText("answer", { session: session ?? "" })
                : taskMenuText("answerOldest", { n: pending.length, session: session ?? "" })}
            </DropdownMenuItem>
            <DropdownMenuSeparator />
          </>
        )}
        <DropdownMenuItem onClick={() => void openTerminal({ ticket: slug })}>
          <SquareTerminalIcon aria-hidden="true" />
          {taskMenuText("openTerminal")}
        </DropdownMenuItem>
        {session === null || prompts === null ? null : (
          <DropdownMenuItem onClick={() => prompts.open(session)}>
            <ScrollTextIcon aria-hidden="true" />
            {taskMenuText("systemPrompt", { session })}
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
                failed: taskMenuText("deleteFailed", { slug }),
                label: taskMenuText("deleteLabel", { slug }),
                run: () => deleteTicket(project, slug),
              }),
              confirm: taskMenuText("delete"),
              description:
                session === null
                  ? taskMenuText("deleteDescription")
                  : taskMenuText("deleteWorking", { session }),
              fields: [],
              title: taskMenuText("deleteTitle", { slug, ticket: ticketWord }),
            })
          }
          variant="destructive"
        >
          {taskMenuText("deleteItem")}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
