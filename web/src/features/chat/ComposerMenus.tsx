import { UPLOAD_MAX } from "@overlord/core/chat/files";
import type { Builtins } from "@overlord/core/chat/useBuiltins";
import {
  EllipsisIcon,
  FileIcon,
  FolderIcon,
  HistoryIcon,
  ImageIcon,
  ListMinusIcon,
  ListTreeIcon,
  MessageSquarePlusIcon,
  PaperclipIcon,
  ScrollTextIcon,
  SquareTerminalIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { useOpenTerminal } from "@/features/terminal/useOpenTerminal";
import { composerText } from "./composer.i18n";
import { ALT } from "./keys";
import { useNavigatorSwitch } from "./navigator/NavigatorToggle";
import { PopoverKey } from "./PopoverSurface";

/** The popup of the bar's two doors: the bar's own surface (10px, hairline ring), rows 32px. */
const POPUP = "w-72 rounded-md p-1 ring-foreground/8";
const ROW =
  "min-h-8 gap-2 rounded-md px-2 text-(length:--text-sm) [&_svg:not([class*='size-'])]:size-3.75";
const NOTE = "ml-auto text-(length:--text-2xs) text-muted-foreground";

/** The 28px icon button of a door: no border or fill until hovered, as the bar already frames it. */
const DOOR = "border-transparent bg-transparent text-muted-foreground";

/** overlordd's upload cap in whole megabytes, as the attach door words it (`100 MB`). */
const UPLOAD_LIMIT = `${UPLOAD_MAX / (1024 * 1024)} MB`;

/** What the attach door offers: an image, any other file (a video), a folder's path. */
export type AttachKind = "image" | "file" | "folder";

/**
 * The attach door, a menu in the bar's grammar: Image and File or video open the file picker (images ride in the
 * prompt, any other file is stored on the host and named by its path); Folder writes an `@` into the box, which
 * completes the session's folders. Pasting or dropping on the bar attaches too, and the footer says so.
 */
export function AttachMenu({
  disabled,
  onPick,
}: {
  readonly disabled: boolean;
  readonly onPick: (kind: AttachKind) => void;
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            aria-label={composerText("attachFile")}
            className={DOOR}
            disabled={disabled}
            size="icon-compact"
            title={composerText("attachTitle", { limit: UPLOAD_LIMIT })}
            variant="ghost"
          />
        }
      >
        <PaperclipIcon />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className={POPUP} side="top">
        <DropdownMenuGroup>
          <DropdownMenuLabel className="flex items-center justify-between px-2 pt-1.5 pb-1 text-(length:--text-2xs) font-semibold tracking-[0.025em] uppercase">
            {composerText("attach")}
            <span className="flex gap-1 font-normal tracking-normal normal-case">
              <PopoverKey>{ALT}</PopoverKey>
              <PopoverKey>A</PopoverKey>
            </span>
          </DropdownMenuLabel>
          <Row
            icon={<ImageIcon />}
            note={composerText("imageNote")}
            onClick={() => onPick("image")}
          >
            {composerText("image")}
          </Row>
          <Row
            icon={<FileIcon />}
            note={composerText("upTo", { limit: UPLOAD_LIMIT })}
            onClick={() => onPick("file")}
          >
            {composerText("fileOrVideo")}
          </Row>
          <Row
            icon={<FolderIcon />}
            note={composerText("folderNote")}
            onClick={() => onPick("folder")}
          >
            {composerText("folder")}
          </Row>
        </DropdownMenuGroup>
        <DropdownMenuSeparator />
        <p className="px-2 py-1.5 text-(length:--text-2xs) text-muted-foreground">
          {composerText("pasteDrop")}
        </p>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function Row({
  children,
  icon,
  note,
  onClick,
}: {
  readonly children: ReactNode;
  readonly icon: ReactNode;
  readonly note: string;
  readonly onClick: () => void;
}) {
  return (
    <DropdownMenuItem className={ROW} onClick={onClick}>
      {icon}
      {children}
      <span className={NOTE}>{note}</span>
    </DropdownMenuItem>
  );
}

/** A switch row of the view group: the checkbox item's own right padding keeps its tick clear of the label. */
const SWITCH_ROW =
  "min-h-8 gap-2 rounded-md text-(length:--text-sm) [&_svg:not([class*='size-'])]:size-3.75";
const HEADING =
  "px-2 pt-1.5 pb-1 text-(length:--text-2xs) font-semibold tracking-[0.025em] uppercase";

/**
 * The chat's view, rows of the "…" door at every size: Details, the Navigator and the system prompt, and the Terminal
 * where the head has no button for it (a phone's).
 */
export function ChatViewItems({
  details,
  onDetails,
  project,
  session,
  terminal,
}: {
  /** Whether every run of thinking and tool calls is drawn open. */
  readonly details: boolean;
  readonly onDetails: (on: boolean) => void;
  readonly project: string;
  readonly session: string;
  /** Offer Open a terminal: the head carries no Terminal button of its own. */
  readonly terminal: boolean;
}) {
  const navigator = useNavigatorSwitch();
  const openTerminal = useOpenTerminal(project);
  const dock = useDockOrNull();
  const main = dock?.main;
  return (
    <DropdownMenuGroup>
      <DropdownMenuLabel className={HEADING}>{composerText("thisChat")}</DropdownMenuLabel>
      <DropdownMenuCheckboxItem
        checked={details}
        className={SWITCH_ROW}
        // The sheet closes on a switch, so the change it made shows in the thread it covered.
        closeOnClick
        onCheckedChange={onDetails}
      >
        <ListTreeIcon />
        {composerText("details")}
      </DropdownMenuCheckboxItem>
      <DropdownMenuCheckboxItem
        checked={navigator.on}
        className={SWITCH_ROW}
        closeOnClick
        onCheckedChange={navigator.set}
      >
        <navigator.Icon />
        {composerText("navigator")}
      </DropdownMenuCheckboxItem>
      {terminal ? (
        <DropdownMenuItem
          className={ROW}
          onClick={() => void openTerminal(session === main ? {} : { session })}
        >
          <SquareTerminalIcon />
          {composerText("openTerminal")}
        </DropdownMenuItem>
      ) : null}
      {dock === null ? null : (
        <DropdownMenuItem className={ROW} onClick={() => dock.prompts.open(session)}>
          <ScrollTextIcon />
          {composerText("systemPrompt")}
        </DropdownMenuItem>
      )}
    </DropdownMenuGroup>
  );
}

/**
 * The "…" door: the conversation's actions (the model and thinking live in their own chips), and the chat's `view`
 * above them. Rewind and summarise open their dialogs; Start a new conversation is last, apart from them by a
 * rule. A stopped session takes no conversation action, so only the view is offered then; while the session does not
 * answer (`live` false) its actions are greyed and the view still works.
 */
export function MoreMenu({
  builtins,
  live,
  stopped,
  view,
}: {
  readonly builtins: Builtins;
  readonly live: boolean;
  readonly stopped: boolean;
  readonly view?: ReactNode;
}) {
  if (stopped && view === undefined) {
    return null;
  }
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            aria-label={composerText(view === undefined ? "moreConversation" : "moreChat")}
            className={DOOR}
            disabled={!live && view === undefined}
            size="icon-compact"
            variant="ghost"
          />
        }
      >
        <EllipsisIcon />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className={POPUP} side="top">
        {view === undefined ? null : (
          <>
            {view}
            {stopped ? null : <DropdownMenuSeparator />}
          </>
        )}
        {stopped ? null : (
          <>
            <DropdownMenuGroup>
              <DropdownMenuLabel className={HEADING}>
                {composerText("conversation")}
              </DropdownMenuLabel>
              <DropdownMenuItem
                className={ROW}
                disabled={!live}
                onClick={() => builtins.run("tree", "")}
              >
                <HistoryIcon />
                {composerText("rewind")}
              </DropdownMenuItem>
              <DropdownMenuItem
                className={ROW}
                disabled={!live}
                onClick={() => builtins.run("compact", "")}
              >
                <ListMinusIcon />
                {composerText("summariseRoom")}
              </DropdownMenuItem>
            </DropdownMenuGroup>
            <DropdownMenuSeparator />
            <DropdownMenuItem
              className={ROW}
              disabled={!live}
              onClick={() => builtins.run("new", "")}
            >
              <MessageSquarePlusIcon />
              {composerText("startNew")}
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
