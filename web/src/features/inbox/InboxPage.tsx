import type { Snapshot, TableTicket, TodoCounts, TodoListed } from "@overlord/api/client/types.gen";
import { PAGE_SIZES } from "@overlord/api/todos";
import { glanceOf } from "@overlord/core/inbox/glance";
import { markSeenAct, newTodoPrompt } from "@overlord/core/inbox/newTodo";
import { inReplyOrder } from "@overlord/core/inbox/rows";
import { type Paging, useInboxPage } from "@overlord/core/inbox/useInboxPage";
import { INBOX_VIEW, needsReplyOn, shownCount } from "@overlord/core/inbox/view";
import { type PanelLink, sessionLink, usePanel } from "@overlord/core/panel/context";
import { sameFilters } from "@overlord/core/table/filters";
import type { View } from "@overlord/core/table/view";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { CheckCheckIcon, InboxIcon, MailCheckIcon, PlusIcon } from "lucide-react";
import { useRef } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import { PageHeader } from "@/components/page/PageHeader";
import { usePanelActions } from "@/components/panel/actions";
import { useListMotion } from "@/components/ui/animated-list";
import { Button } from "@/components/ui/button";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { useDockLayoutOrNull } from "@/features/dock/DockProvider";
import { useDockSheet } from "@/features/dock/dockSheet";
import { ItemSlot } from "@/features/dock/tabs/ItemSlot";
import { COMPACT_ICON } from "@/features/table/compact";
import { Pager } from "@/features/table/Pager";
import { usePanelFocus, usePanelSteps } from "@/features/table/panelParts";
import type { AttentionTone } from "@/features/table/rows";
import { Code } from "@/features/table/TableEmpty";
import { useDataTable } from "@/features/table/useDataTable";
import type { InAppLink } from "@/lib/links";
import { BulkTodoActions } from "./BulkTodoActions";
import { todoColumns } from "./columns";
import { InboxFilters } from "./filters";
import { InboxGlance } from "./Glance";
import { inboxPageText } from "./InboxPage.i18n";
import { TodoPanel } from "./TodoPanel";

/** How loudly a todo's row calls for the owner: a failed one is down, one that asks a question waits on them. */
function todoAttention(state: string): AttentionTone | undefined {
  if (state === "error") {
    return "destructive";
  }
  return state === "ask" ? "info" : undefined;
}

/**
 * The header's action: one of the user's own todos to send. In a compact toolbar it is a plus in the primary tone, the one
 * coloured icon in the row; elsewhere (the empty state, a failed read) the full button.
 */
function NewTodo() {
  const { vocab, project, prompt } = usePanel();
  const noun = word(vocab, "todo");
  return (
    <Button
      className={cn(COMPACT_ICON, "@max-3xl/toolbar:text-primary @max-3xl/toolbar:hover:bg-accent")}
      onClick={() => prompt(newTodoPrompt(vocab, project))}
      size="header"
      title={inboxPageText("newTodo", { todo: noun })}
    >
      <PlusIcon className="@3xl/toolbar:hidden" />
      <span className="@max-3xl/toolbar:sr-only">{inboxPageText("newTodo", { todo: noun })}</span>
    </Button>
  );
}

/**
 * The same action as the View menu's first row, where a phone reaches it: the header line carries three icons, the
 * bell and the dock's button as it is, and the title needs the rest. The plus keeps the primary tone, so the one
 * coloured control of the page is still the one that adds a todo.
 */
function NewTodoItem() {
  const { vocab, project, prompt } = usePanel();
  const noun = word(vocab, "todo");
  return (
    <DropdownMenuItem onClick={() => prompt(newTodoPrompt(vocab, project))}>
      <PlusIcon className="text-primary" /> {inboxPageText("newTodo", { todo: noun })}
    </DropdownMenuItem>
  );
}

/** The server's answer to the view, as the page draws it. */
export type InboxTodos = {
  /** The page the server just drew, in its order. */
  readonly rows: readonly TodoListed[];
  /** Every todo the view matches, on every page. */
  readonly total: number;
  /** The tabs' and the filter menus' counts under every other filter; undefined while the first page is unread. */
  readonly counts: TodoCounts | undefined;
  readonly paging: Paging;
  /** Why the todos could not be read; null when they were. */
  readonly error: string | null;
};

/** The todo whose panel is open beside the table, and how the page moves it. */
export type InboxPanel = {
  /** The todo whose panel is open, by its id; null when none is. */
  readonly shown: string | null;
  /** The page with the todo `id`'s panel open, as a link. */
  readonly hrefOf: (id: string) => string;
  /** Opens the todo `id`'s panel; null closes it. */
  readonly show: (id: string | null) => void;
};

/**
 * The Messages page: the user's todos, the inbound messages the scouts found among them, and one page of the server's
 * answer to the view (the rows, the total, the filter menus' counts): the filters, the search, the order and the
 * paging are the server's. Its default view is every todo the user can act on, most pressing first; the Needs reply
 * chip narrows it to the inbound messages waiting on a reply, grouped by where each stands on it. The pager under the
 * table jumps to any page, which reads only that page's rows. Keep in mind notes stay in the Brief. A row opens the
 * todo's panel beside the table (named in the URL's `todo`); a linked ticket in its Task cell opens that ticket's
 * session chat. Rows select for Done, Postpone and Cancel in bulk, the page's or every todo the view matches. A failed
 * todos read says so in place of the table, never as "no todos".
 */
export function InboxPage({
  snapshot,
  todos,
  project,
  open,
  hrefOf,
  now,
  view,
  onView,
  panel,
}: {
  readonly snapshot: Snapshot;
  readonly todos: InboxTodos;
  readonly project: string;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly now: number;
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly panel: InboxPanel;
}) {
  const { rows, total, counts, paging, error } = todos;
  const { shown: shownTodo, hrefOf: hrefOfTodo, show } = panel;
  // A row its own action just closed or postponed leaves at once; the panel still reads it until the refetch drops it.
  const motion = useListMotion();
  const { drawn, held, leave, openRow, page, stay } = useInboxPage({
    counts,
    motion,
    paging,
    rows,
    shown: shownTodo,
    snapshot,
    total,
  });
  const vocab = snapshot.vocab;
  // Nothing at all to show only under the default filters: a filter that matches nothing (Needs reply with no message)
  // keeps its bar, so it can be switched off again.
  const nothing = held === 0 && sameFilters(view.filters, INBOX_VIEW.filters);
  const replyView = needsReplyOn(view);
  // The page sits outside the workspace context it provides, so Mark seen sends through its own hook.
  const act = usePanelActions(project);
  const glance = glanceOf(counts);
  const many = word(vocab, "todo", { many: true });
  const noun = word(vocab, "todo");
  const dock = useDockLayoutOrNull();
  const heading = useRef<HTMLHeadingElement>(null);
  const peek = usePanelFocus({
    shown: shownTodo,
    drawn: openRow !== null,
    hrefOf: hrefOfTodo,
    fallback: heading,
    sheet: useDockSheet(),
  });
  const sessionChatLinkOf = (ticket: TableTicket): InAppLink | null => {
    if (ticket.session === null) {
      return null;
    }
    const link = sessionLink(ticket.session, project);
    return { follow: () => open(link), href: hrefOf(link) };
  };
  const list = useDataTable({
    bulk: (chosen, clear, all) => (
      <BulkTodoActions
        all={all ? { total, view } : null}
        clear={clear}
        motion={motion}
        todos={chosen.map((r) => r.todo)}
      />
    ),
    columns: todoColumns(vocab, now, sessionChatLinkOf, {
      onLeave: leave,
      onStay: stay,
      peek: dock !== null && dock.mode === "column" && dock.visible,
    }),
    defaults: {
      // Grouped by reply (Needs reply), the messages already answered or set aside start folded under the ones to answer.
      folded: ["reply:answered", "reply:ignored"],
      sort: INBOX_VIEW.sort,
    },
    empty: {
      action: <NewTodo />,
      description: inboxPageText.rich("emptyDescription", {
        // i18n-ignore: a CLI command
        code: () => <Code>overlord todo add</Code>,
        main: word(vocab, "main-session"),
        scouts: word(vocab, "scout", { many: true }),
        todo: noun,
      }),
      icon: <InboxIcon />,
      title: inboxPageText("emptyTitle", { todos: many }),
    },
    groups: [{ id: "reply", label: inboxPageText("reply") }],
    label: inboxPageText("messages"),
    motion,
    name: "inbox",
    noun: (n) => word(vocab, "todo", { count: n }),
    onView,
    remote: {
      empty: nothing,
      count: shownCount(total, view, counts, (n) => word(vocab, "todo", { count: n })),
      defaults: INBOX_VIEW.filters,
      none: replyView
        ? {
            description: inboxPageText("noMessageDescription"),
            icon: <MailCheckIcon />,
            title: inboxPageText("noMessage"),
          }
        : {
            description: inboxPageText("nothingDescription", { todo: noun }),
            icon: <CheckCheckIcon />,
            title: inboxPageText("nothing"),
          },
      total,
    },
    rowId: (r) => r.todo.id,
    rowOptions: {
      current: openRow === null ? null : shownTodo,
      link: (r) => ({ follow: () => show(r.todo.id), href: hrefOfTodo(r.todo.id) }),
      // The todos that wait on the owner or have failed are the table's loud rows, as a stuck task is on Tasks.
      attention: (r) => todoAttention(r.todo.state),
      hint: (r) => (r.todo.unseen ? inboxPageText("notSeen") : null),
      name: (r) => r.todo.title,
    },
    rows: view.group === "reply" ? inReplyOrder(drawn) : drawn,
    selectable: true,
    toolbarOptions: {
      searchLabel: inboxPageText("search", { todos: many }),
      secondaryTools: (onScreen) => {
        const ids = onScreen.filter((r) => r.todo.unseen).map((r) => r.todo.id);
        return ids.length === 0
          ? []
          : [
              {
                icon: <CheckCheckIcon />,
                id: "seen",
                label: inboxPageText("markSeen", { n: ids.length }),
                onSelect: () => act(markSeenAct(ids, project)),
              },
            ];
      },
      phoneTool: <NewTodoItem />,
      tools: () => <NewTodo />,
    },
    view,
  });
  usePanelSteps(openRow === null ? null : shownTodo, list.order, show);
  const table = error === null;
  // A failed read still leaves the way to add a todo.
  const toolbar = table ? list.toolbar : <NewTodo />;
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={vocab}>
      <div className="flex flex-col gap-4 tabular-nums max-md:gap-2">
        <ItemSlot
          channels={openRow?.channels ?? []}
          close={() => show(null)}
          kind="todo"
          select={show}
          selected={openRow === null ? null : openRow.todo.id}
          title={openRow === null ? "" : openRow.todo.title}
        >
          {openRow === null ? null : (
            <TodoPanel
              key={openRow.todo.id}
              now={now}
              onClose={() => show(null)}
              onLeave={leave}
              onStay={stay}
              ref={peek}
              row={openRow}
              sessionChatLink={openRow.task === null ? null : sessionChatLinkOf(openRow.task)}
            />
          )}
        </ItemSlot>
        <PageHeader
          headingRef={heading}
          title={inboxPageText("messages")}
          toolbar={toolbar || undefined}
        />
        {glance === undefined || held === 0 || !table ? null : (
          <InboxGlance glance={glance} vocab={vocab} />
        )}
        {!nothing ? (
          <InboxFilters
            counts={counts}
            defaults={INBOX_VIEW.filters}
            onView={onView}
            view={view}
            vocab={vocab}
          />
        ) : null}
        {table ? (
          // The block takes the scroller's height left under the filters, so a short list still ends at the pager on
          // its bottom edge; a longer one runs past it and the pager sticks there.
          <div className="flex grow flex-col gap-2">
            <div
              aria-busy={paging.loading}
              className={cn(
                "transition-opacity",
                paging.loading && "opacity-60 motion-reduce:opacity-80",
              )}
            >
              {list.body}
            </div>
            {total > 0 ? (
              <Pager
                className="mt-auto"
                loading={paging.loading}
                noun={(n) => word(vocab, "todo", { count: n })}
                onPage={paging.onPage}
                onSize={paging.onSize}
                page={page}
                size={paging.size}
                sizes={PAGE_SIZES}
                total={total}
              />
            ) : null}
          </div>
        ) : null}
        {error === null ? null : (
          <ErrorLine>{inboxPageText("readFailed", { error, todos: many })}</ErrorLine>
        )}
        {list.selectionHeight === 0 ? null : (
          <div aria-hidden="true" className="shrink-0" style={{ height: list.selectionHeight }} />
        )}
      </div>
    </WorkspacePage>
  );
}
