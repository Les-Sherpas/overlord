import type { PanelLink } from "@overlord/core/panel/context";
import type { ReactNode } from "react";
import { buttonVariants } from "@/components/atoms/Button";
import { EmptyState } from "@/components/molecules/EmptyState";
import { followInApp } from "@/lib/links";

/**
 * What a page says while its feature is switched off: why, and a button to the settings section that switches it back
 * on (`label` defaults to "Change in Settings"). `settings` is the panel link to that section; `hrefOf` and `open` are
 * the page's own, so a plain click moves in the app and a modified click is the browser's.
 */
export function FeatureOff({
  icon,
  title,
  description,
  settings,
  label = "Change in Settings",
  hrefOf,
  open,
}: {
  readonly icon: ReactNode;
  readonly title: string;
  readonly description: ReactNode;
  readonly settings: PanelLink;
  readonly label?: string;
  readonly hrefOf: (link: PanelLink) => string;
  readonly open: (link: PanelLink) => void;
}) {
  return (
    <EmptyState
      action={
        <a
          className={buttonVariants({ variant: "outline" })}
          href={hrefOf(settings)}
          onClick={(event) => followInApp(event, () => open(settings))}
        >
          {label}
        </a>
      }
      description={description}
      icon={icon}
      title={title}
    />
  );
}
