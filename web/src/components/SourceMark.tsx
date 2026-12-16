/**
 * Where a todo comes from, drawn the same everywhere a source shows (Settings → Integrations, the Inbox, a todo's panel, the
 * Brief): the icon the user uploaded for the source, else the service's own logo, else a generic mark. Two sources of one
 * service (Gmail work, Gmail personal) share its logo and differ by a corner letter, which reads at 24px, in either
 * theme and without colour. Logos and their licences: `src/assets/source-icons/NOTICE.md`.
 */

import { useSourceIcons } from "@overlord/api/sources";
import { Ctx } from "@overlord/core/panel/context";
import { SOURCE_NAMES, sourceLabel } from "@overlord/core/sources";
import { InboxIcon, PencilLineIcon } from "lucide-react";
import { useContext } from "react";
import gmail from "@/assets/source-icons/gmail.svg";
import imessage from "@/assets/source-icons/imessage.svg";
import slack from "@/assets/source-icons/slack.svg";
import whatsapp from "@/assets/source-icons/whatsapp.svg";

/**
 * Each known channel's logo; none for what the user typed themself, which is no service. Names and corner letters:
 * `SOURCE_NAMES`.
 */
const LOGOS: Readonly<Record<string, string | null>> = {
  "gmail-perso": gmail,
  "gmail-work": gmail,
  imessage,
  panel: null,
  slack,
  whatsapp,
};

const SIZES = {
  md: { badge: "size-4 text-(length:--text-2xs)", chip: "size-8", glyph: "size-4", logo: "p-1.5" },
  sm: { badge: "size-4 text-(length:--text-2xs)", chip: "size-6", glyph: "size-3.5", logo: "p-1" },
} as const;

type SourceSize = keyof typeof SIZES;

/**
 * One source's round mark from what it is given: `icon`, the user's upload, fills the circle; otherwise the logo, inset so
 * the circle never clips it, with its corner letter. Named by the source's label unless `decorative` (a label beside
 * it already names it).
 */
export function SourceGlyph({
  channel,
  icon,
  size = "sm",
  decorative = false,
}: {
  readonly channel: string;
  readonly icon: string | null;
  readonly size?: SourceSize;
  readonly decorative?: boolean;
}) {
  const badge = SOURCE_NAMES[channel]?.badge;
  const label = sourceLabel(channel);
  const s = SIZES[size];
  const named = decorative
    ? ({ "aria-hidden": true } as const)
    : ({ "aria-label": label, role: "img", title: label } as const);
  const Fallback = channel === "panel" ? PencilLineIcon : InboxIcon;
  const logo = icon ?? LOGOS[channel] ?? null;
  return (
    <span
      className={`relative inline-flex shrink-0 items-center justify-center rounded-full border border-border bg-card text-muted-foreground ${s.chip}`}
      data-source={channel}
      {...named}
    >
      {logo === null ? (
        <Fallback aria-hidden="true" className={s.glyph} />
      ) : (
        <img
          alt=""
          className={
            icon === null
              ? `size-full object-contain ${s.logo}`
              : "size-full rounded-full object-cover"
          }
          draggable={false}
          src={logo}
        />
      )}
      {icon === null && badge !== undefined ? (
        <span
          aria-hidden="true"
          className={`absolute -right-1 -bottom-1 inline-flex items-center justify-center rounded-full bg-foreground font-semibold leading-none text-background ring-2 ring-card ${s.badge}`}
          data-badge={badge}
        >
          {badge}
        </span>
      ) : null}
    </span>
  );
}

/** One channel's mark, with the workspace's uploaded icon when there is one. */
export function SourceMark({
  channel,
  size = "sm",
  decorative = false,
}: {
  readonly channel: string;
  readonly size?: SourceSize;
  readonly decorative?: boolean;
}) {
  const project = useContext(Ctx)?.project ?? null;
  const icons = useSourceIcons(project);
  return (
    <SourceGlyph
      channel={channel}
      decorative={decorative}
      icon={icons.get(channel) ?? null}
      size={size}
    />
  );
}

/** A todo's channels as overlapping marks, each named by its source. */
export function SourceMarks({ channels }: { readonly channels: readonly string[] }) {
  return (
    <span className="flex -space-x-1.5">
      {channels.map((c) => (
        <SourceMark channel={c} key={c} />
      ))}
    </span>
  );
}
