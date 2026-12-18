import type { Delivery } from "@overlord/core/chat/delivery";
import type { Builtins } from "@overlord/core/chat/useBuiltins";
import type { ReactNode } from "react";
import { CompactDialog } from "@/features/usage/CompactDialog";
import { ActionButton, DELIVERY_ICONS } from "./ActionButton";
import { NewConversationDialog } from "./NewConversationDialog";
import { ResumeDialog } from "./ResumeDialog";
import { RouteChooser, RouteControl } from "./RouteControl";
import { TreeDialog } from "./TreeDialog";

/** The sigil before the box: the shell's `❯`, or the checked destination's glyph while a turn runs. */
export function PromptSigil({ route }: { readonly route: Delivery | null }) {
  const Icon = route === null ? null : DELIVERY_ICONS[route];
  return (
    <span aria-hidden="true" className="shrink-0 pt-0.5 text-primary">
      {Icon === null ? (
        // The shell's prompt, in the mono: the box is where the owner types.
        <span className="font-mono text-base leading-none font-semibold">❯</span>
      ) : (
        <Icon className="size-3.75" />
      )}
    </span>
  );
}

/** The hint naming the chip under the pointer or caret, drawn over its mark at `at` in the box's frame. */
export function ChipTip({
  at,
  children,
  id,
}: {
  readonly at: { readonly left: number; readonly top: number };
  readonly children: ReactNode;
  readonly id: string;
}) {
  return (
    <div
      className="pointer-events-none absolute z-pane-popover w-max max-w-xs -translate-y-full rounded-md bg-foreground px-3 py-1.5 text-xs text-background shadow-md"
      id={id}
      role="tooltip"
      // The frame may be narrower than the tip: it never reaches past the composer's right edge.
      style={{
        left: at.left,
        top: at.top - 6,
        maxWidth: `max(4rem, calc(100% - ${Math.max(0, at.left)}px))`,
      }}
    >
      {children}
    </div>
  );
}

/** The route (a phone's chooser, else the control) and the one action whose label is the destination. */
export function SendControls({
  armed,
  blocked,
  busy,
  holding,
  live,
  onPress,
  phone,
  route,
  setRoute,
}: {
  /** The Stop button's first press is armed: its second stops the turn. */
  readonly armed: boolean;
  readonly blocked: boolean;
  readonly busy: boolean;
  readonly holding: string | null;
  readonly live: boolean;
  readonly onPress: () => void;
  readonly phone: boolean;
  readonly route: Delivery | null;
  readonly setRoute: (route: Delivery) => void;
}) {
  return (
    <>
      {phone ? (
        <RouteChooser busy={busy} disabled={!live} onChange={setRoute} value={route} />
      ) : (
        <RouteControl busy={busy} disabled={!live} onChange={setRoute} value={route} />
      )}
      <span className="ml-1.5" />
      <ActionButton
        armed={armed}
        blocked={blocked}
        holding={holding}
        onPress={onPress}
        route={route}
      />
    </>
  );
}

/** The dialogs the composer's own commands open: `/compact`'s yes, a new conversation's, and the tree's rewind. */
export function ComposerDialogs({
  builtins,
  onEditorText,
  onRewound,
  project,
  session,
}: {
  readonly builtins: Builtins;
  /** A rewound message, as the agent holds it (its chips as wire text), goes back in the box. */
  readonly onEditorText: (editorText: string) => void;
  readonly onRewound: () => void;
  readonly project: string;
  readonly session: string;
}) {
  return (
    <>
      <CompactDialog session={session} compact={builtins.compact} />
      <NewConversationDialog session={session} newConversation={builtins.newConversation} />
      <ResumeDialog session={session} resume={builtins.resume} />
      <TreeDialog
        session={session}
        onEditorText={onEditorText}
        onOpenChange={builtins.tree.setOpen}
        onRewound={onRewound}
        open={builtins.tree.open}
        project={project}
      />
    </>
  );
}
