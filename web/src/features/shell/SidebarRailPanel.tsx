/**
 * The rail: its head (the brand zone), its home, then the workspace's pages under their label, each an item of the rail's
 * one rhythm (`packages/core/src/tokens/spacing.ts`, `--rail-*`): the first item one gap under the head, every two items
 * one gap apart. Folded to the icon rail it is one square item per page, the label gone and no number on any icon: an
 * item's counts are in its tooltip.
 *
 * Its items never come and go: every page is always an item (`useRailLinks`), so a count arriving or a feature switching
 * off changes a number, never the rail's height.
 */

import type { Vocab } from "@overlord/api/vocab";
import type { MainState } from "@overlord/core/shell/mainState";
import type { RailLink } from "@overlord/core/shell/useShell";
import { word } from "@overlord/core/vocab";
import { Link } from "@tanstack/react-router";
import {
  BrainIcon,
  BriefcaseBusinessIcon,
  CalendarClockIcon,
  CpuIcon,
  GlobeIcon,
  InboxIcon,
  ListTodoIcon,
  type LucideIcon,
  NotebookPenIcon,
  SettingsIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSub,
  SidebarMenuSubButton,
  SidebarMenuSubItem,
  SidebarRail,
} from "@/components/ui/sidebar";
import { NotifyBell } from "@/features/notify/Bell";
import { BrandZone, RAIL_HEAD } from "./BrandZone";
import { MainHome } from "./MainHome";
import { RailLinkCounts } from "./railIndicators";
import { shellText } from "./shell.i18n";

/** The icon each rail page wears. */
const RAIL_ICONS: Readonly<Record<RailLink["to"], LucideIcon>> = {
  "/browser": GlobeIcon,
  "/memory": BrainIcon,
  "/messages": InboxIcon,
  "/notes": NotebookPenIcon,
  "/processes": CpuIcon,
  "/roles": BriefcaseBusinessIcon,
  "/schedules": CalendarClockIcon,
  "/tasks": ListTodoIcon,
};

/** A rail page's icon, worn by the rail's item and the phone's tab alike. */
export function RailIcon({ to }: { readonly to: RailLink["to"] }) {
  const Icon = RAIL_ICONS[to];
  return <Icon />;
}

/** A page's tooltip: its word, then what its counts say (`tip`, else `words`, else the bare count above zero). */
function railTip(link: RailLink): string {
  const said = link.tip ?? link.words ?? (link.count ? String(link.count) : null);
  return said === null ? link.label : `${link.label} · ${said}`;
}

/**
 * The rail, drawn by the shell and by its stories. `pathname` is the address the pages' `current` is read from,
 * `section` the page a chat under one of them sits under, `child` the session named under Sessions while another
 * session's chat is open. Nothing here reaches overlordd: the shell hands in its data.
 */
export function SidebarRailPanel({
  child,
  footer,
  links,
  main,
  mainWord,
  onHome,
  pathname,
  project,
  section,
  vocab,
  workspace,
}: {
  /** The session named under Sessions, while another session's chat is open; null otherwise. */
  readonly child: string | null;
  /** What a phone's sheet carries at its foot (its usage, the queue, overlordd's menu); nothing on a desk. */
  readonly footer?: ReactNode;
  readonly links: readonly RailLink[];
  readonly main: MainState;
  /** The vocabulary's word for the main session, in sentence case ("Lead"). */
  readonly mainWord: string;
  /** Whether the home (the main session's chat) is the current page. */
  readonly onHome: boolean;
  readonly pathname: string;
  readonly project: string;
  /** The page under which a chat is open: the rail's current item, when the chat itself is the page. */
  readonly section: string;
  readonly vocab: Vocab;
  /** The workspace's name; null while it has none, and its key stands in. */
  readonly workspace: string | null;
}) {
  const query = { project };
  return (
    <Sidebar collapsible="icon">
      <SidebarHeader className={RAIL_HEAD}>
        <BrandZone project={project} workspace={workspace} />
      </SidebarHeader>
      <SidebarContent>
        <nav aria-label={shellText("primary")} className="contents">
          {/* The home is the rail's first item, above the workspace's pages. Its group and the pages' are separate so the
              label can sit between them; neither group pads or gaps, so the label is the only thing off the rhythm. */}
          <SidebarGroup>
            <SidebarGroupContent>
              <SidebarMenu>
                <SidebarMenuItem>
                  <MainHome active={onHome} main={main} mainWord={mainWord} project={project} />
                </SidebarMenuItem>
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
          <SidebarGroup>
            <SidebarGroupLabel>{word(vocab, "workspace", { sentence: true })}</SidebarGroupLabel>
            <SidebarGroupContent>
              <SidebarMenu>
                {links.map((link) => {
                  const under = link.to === "/tasks" ? child : null;
                  return (
                    <SidebarMenuItem key={link.to}>
                      <SidebarMenuButton
                        // i18n-ignore: an ARIA token
                        aria-current={pathname === link.to ? "page" : undefined}
                        // A child page under this one holds the fill; folded, where no child is drawn, this item takes
                        // it back (`childCurrent`).
                        childCurrent={under !== null}
                        isActive={section === link.to}
                        tooltip={railTip(link)}
                        render={<Link search={query} to={link.to} />}
                      >
                        <RailIcon to={link.to} />
                        <span>{link.label}</span>
                        <RailLinkCounts alarm={link.alarm} count={link.count} words={link.words} />
                      </SidebarMenuButton>
                      {under === null ? null : (
                        <SidebarMenuSub>
                          <SidebarMenuSubItem>
                            <SidebarMenuSubButton
                              aria-current="page"
                              isActive={true}
                              render={
                                <Link
                                  params={{ name: under }}
                                  search={query}
                                  to="/sessions/$name"
                                />
                              }
                            >
                              <span>{under}</span>
                            </SidebarMenuSubButton>
                          </SidebarMenuSubItem>
                        </SidebarMenuSub>
                      )}
                    </SidebarMenuItem>
                  );
                })}
                <SidebarMenuItem>
                  <NotifyBell variant="rail" />
                </SidebarMenuItem>
                <SidebarMenuItem>
                  <SidebarMenuButton
                    // i18n-ignore: an ARIA token
                    aria-current={pathname === "/settings" ? "page" : undefined}
                    isActive={pathname === "/settings"}
                    render={<Link search={query} to="/settings" />}
                    tooltip={shellText("settings")}
                  >
                    <SettingsIcon />
                    <span>{shellText("settings")}</span>
                  </SidebarMenuButton>
                </SidebarMenuItem>
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
        </nav>
      </SidebarContent>
      {footer === undefined ? null : <SidebarFooter>{footer}</SidebarFooter>}
      <SidebarRail />
    </Sidebar>
  );
}
