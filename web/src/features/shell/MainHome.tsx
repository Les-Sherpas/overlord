/**
 * The rail's home, its first item under the head: the way into the chat with the main session, named by the
 * vocabulary's word for it. A rail item like the others (accent fill while current), its state a dot on its icon and the
 * asks waiting on the user beside its word; its name and tooltip add the session's generated name and its state.
 */

import { homeName, type MainState } from "@overlord/core/shell/mainState";
import { Link } from "@tanstack/react-router";
import { MessageSquareIcon } from "lucide-react";
import { SidebarMenuButton, useSidebar } from "@/components/ui/sidebar";
import { asksWord } from "./asksWord";
import { RailDot, RailLinkCounts } from "./railIndicators";

/**
 * The home item: the main session's word linking `/`, current on `/` and on the main session's own chat (`active`),
 * where it takes the rail's accent fill. Its state rides the icon as the rail's own dot, its asks sit at its end; folded,
 * the dot stays on the icon and the asks are in the tooltip, like every other item's count.
 */
export function MainHome({
  active,
  main,
  mainWord,
  project,
}: {
  readonly active: boolean;
  readonly main: MainState;
  /** The vocabulary's word for the main session, in sentence case ("Lead"). */
  readonly mainWord: string;
  readonly project: string;
}) {
  const { isMobile } = useSidebar();
  const who = main.name === null ? mainWord : `${mainWord} (${main.name})`;
  const asks = main.asks === 0 ? "" : ` · ${asksWord(main.asks)}`;
  return (
    <SidebarMenuButton
      // i18n-ignore: an ARIA token
      aria-current={active ? "page" : undefined}
      aria-label={homeName(mainWord, main)}
      isActive={active}
      tooltip={{ children: `${who}${asks} · ${main.state}`, hidden: isMobile }}
      render={<Link search={{ project }} to="/" />}
    >
      <span
        aria-hidden="true"
        className="relative flex size-4 shrink-0 items-center justify-center"
      >
        <MessageSquareIcon />
        <RailDot tone={main.tone} />
      </span>
      <span>{mainWord}</span>{" "}
      {/* The space node: a count that runs into the word ("Lead2") is one token to axe's label-in-name rule, and no
          name can hold it. A flex container renders a whitespace-only item as nothing; the asks are the rail's own warn
          count, folded away with every other label. */}
      <RailLinkCounts alarm={main.asks} pill="warn" />
    </SidebarMenuButton>
  );
}
