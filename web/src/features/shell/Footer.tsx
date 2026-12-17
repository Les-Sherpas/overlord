/**
 * overlordd's cell: a dot saying whether it answers, the installed version and what the upgrade is doing, which opens
 * the actions menu (upgrade, settings, theme, one-key shortcuts, sign out). It starts the footer strip on a wide
 * screen (`strip`), and closes the rail's sheet on a phone (`sheet`), which has no strip. The app's one health dot is
 * this one.
 */

import { messageOf } from "@overlord/api/errors";
import { useSignOut } from "@overlord/api/shell/useSignOut";
import { type FooterTone, useFooter } from "@overlord/core/shell/footer";
import { loud, versionText } from "@overlord/core/upgrade/upgrade";
import { useNavigate } from "@tanstack/react-router";
import { cn } from "cn";
import {
  CircleArrowUpIcon,
  EllipsisVerticalIcon,
  KeyboardIcon,
  LogOutIcon,
  MonitorIcon,
  MoonIcon,
  RotateCwIcon,
  ServerIcon,
  SettingsIcon,
  SunIcon,
} from "lucide-react";
import { useTheme } from "next-themes";
import { useState } from "react";
import { STRIP_CELL } from "@/components/page/strip";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { SidebarMenu, SidebarMenuButton, SidebarMenuItem } from "@/components/ui/sidebar";
import { UpgradeDialog } from "@/features/upgrade/UpgradeDialog";
import { setSingleKeys, useSingleKeys } from "@/lib/keys";
import { postFailure } from "@/lib/notify";
import { clearOnSignOut } from "@/lib/visitState";
import { RestartDialog } from "./RestartDialog";
import { shellText } from "./shell.i18n";

const THEMES = [
  { icon: SunIcon, say: "themeLight", value: "light" },
  { icon: MoonIcon, say: "themeDark", value: "dark" },
  { icon: MonitorIcon, say: "themeSystem", value: "system" },
] as const;

const LINE: Record<FooterTone, string> = {
  busy: "text-info",
  down: "text-warn",
  failed: "text-destructive",
  loud: "text-primary",
  ok: "text-muted-foreground",
};

/** The dot says whether overlordd answers, nothing else. */
const DOT: Record<"answering" | "silent", string> = {
  answering: "bg-ok-core",
  silent: "bg-warn-core",
};

export function Footer({
  onSettings,
  variant = "strip",
}: {
  /** Goes to the settings page. */
  readonly onSettings: () => void;
  readonly variant?: "strip" | "sheet";
}) {
  const { filled, name, silent, status, upgrade, version } = useFooter();
  const { theme, setTheme } = useTheme();
  const singleKeys = useSingleKeys();
  const navigate = useNavigate();
  const signOutCall = useSignOut();
  const [upgrading, setUpgrading] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const dot = DOT[silent ? "silent" : "answering"];
  const signOut = async () => {
    try {
      await signOutCall();
      clearOnSignOut();
      await navigate({ to: "/login" });
    } catch (thrown) {
      postFailure(shellText("signOutFailed"), messageOf(thrown), { area: shellText("account") });
    }
  };
  // The spaces between the spans make the text read as words ("overlord a1b2c3d Up to date"), which the label must
  // contain for speech input; flex and grid lay out none of them.
  const trigger =
    variant === "strip" ? (
      <DropdownMenuTrigger
        aria-label={shellText("actions", { name, status: status.line })}
        className={cn(STRIP_CELL, "shrink-0 data-popup-open:bg-accent")}
      >
        <span aria-hidden="true" className={cn("size-2 shrink-0 rounded-full", dot)} />
        {/* i18n-ignore: the product's name */}
        <span className="font-medium text-foreground">overlord</span>{" "}
        {version === null ? null : <span className="font-mono text-2xs">{version}</span>}{" "}
        {filled ? (
          <CircleArrowUpIcon aria-hidden="true" className="size-3.5 shrink-0 text-primary" />
        ) : null}
        <span className={cn("truncate", LINE[status.tone])}>{status.line}</span>
      </DropdownMenuTrigger>
    ) : (
      <DropdownMenuTrigger
        render={
          <SidebarMenuButton
            aria-label={shellText("actions", { name, status: status.line })}
            className="data-popup-open:bg-sidebar-accent data-popup-open:text-sidebar-accent-foreground"
            size="lg"
          />
        }
      >
        <span
          aria-hidden="true"
          className={cn(
            "relative flex size-8 shrink-0 items-center justify-center rounded-lg",
            filled ? "bg-primary text-primary-foreground" : "bg-muted text-muted-foreground",
          )}
        >
          {filled ? <CircleArrowUpIcon /> : <ServerIcon />}
          <span
            className={cn(
              "absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full ring-2 ring-sidebar",
              dot,
            )}
          />
        </span>
        <span className="grid min-w-0 flex-1 text-left leading-tight">
          <span className="flex min-w-0 items-baseline gap-1.5">
            {/* i18n-ignore: the product's name */}
            <span className="truncate font-semibold">overlord</span>{" "}
            {version === null ? null : (
              <span className="font-mono text-2xs text-muted-foreground">{version}</span>
            )}
          </span>{" "}
          <span className={cn("truncate text-2xs", LINE[status.tone])}>{status.line}</span>
        </span>
        <EllipsisVerticalIcon className="ml-auto text-muted-foreground" />
      </DropdownMenuTrigger>
    );
  const menu = (
    <DropdownMenu>
      {trigger}
      <DropdownMenuContent
        // i18n-ignore: an alignment, not words
        align={variant === "strip" ? "start" : "end"}
        className="min-w-56"
        side="top"
      >
        {upgrade === undefined ? null : (
          <DropdownMenuItem onClick={() => setUpgrading(true)}>
            <CircleArrowUpIcon />
            {shellText("upgradeMenu")}
            {loud(upgrade) ? (
              <DropdownMenuShortcut className={LINE[status.tone]}>
                {upgrade.state === "failed"
                  ? shellText("upgradeFailed")
                  : versionText(upgrade.target)}
              </DropdownMenuShortcut>
            ) : null}
          </DropdownMenuItem>
        )}
        <DropdownMenuItem onClick={onSettings}>
          <SettingsIcon />
          {shellText("settingsMenu")}
          <DropdownMenuShortcut>⌘,</DropdownMenuShortcut>
        </DropdownMenuItem>
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>
            <SunIcon className="dark:hidden" />
            <MoonIcon className="hidden dark:block" />
            {shellText("themeMenu")}
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent>
            <DropdownMenuRadioGroup
              onValueChange={(value) => setTheme(String(value))}
              // i18n-ignore: a theme value
              value={theme ?? "system"}
            >
              {THEMES.map((option) => (
                <DropdownMenuRadioItem key={option.value} value={option.value}>
                  <option.icon />
                  {shellText(option.say)}
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
        {/* WCAG 2.1.4: a one-character shortcut (/, A) can be turned off. */}
        <DropdownMenuCheckboxItem checked={singleKeys} onCheckedChange={(on) => setSingleKeys(on)}>
          <KeyboardIcon />
          {shellText("oneKeyShortcuts")}
        </DropdownMenuCheckboxItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem onClick={signOut}>
          <LogOutIcon />
          {shellText("signOut")}
        </DropdownMenuItem>
        <DropdownMenuItem onClick={() => setRestarting(true)}>
          <RotateCwIcon />
          {shellText("restart")}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
  const dialog = (
    <>
      {upgrade === undefined ? null : (
        <UpgradeDialog onOpenChange={setUpgrading} open={upgrading} status={upgrade} />
      )}
      <RestartDialog onOpenChange={setRestarting} open={restarting} />
    </>
  );
  if (variant === "strip") {
    return (
      <>
        {menu}
        {dialog}
      </>
    );
  }
  return (
    <SidebarMenu>
      <SidebarMenuItem>
        {menu}
        {dialog}
      </SidebarMenuItem>
    </SidebarMenu>
  );
}
