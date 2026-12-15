/**
 * The settings page's column: the search, then Changed (while anything differs from its default), the sections
 * grouped under their tab, and the Personal group. Each entry says how many of its rows are changed; Secrets carries a
 * neutral alert mark while something in it needs the owner (the pane's callout says what). On a phone the column is
 * the whole first screen.
 */

import {
  CHANGED,
  OWN_PANES,
  OWN_TAB,
  PERSONAL_IDS,
  type SettingsSection,
  TASK_PROMPTS,
} from "@overlord/core/settings/sections";
import { cn } from "cn";
import {
  ActivityIcon,
  ArchiveIcon,
  BookOpenTextIcon,
  BotIcon,
  ChevronRightIcon,
  CircleAlertIcon,
  CircleArrowUpIcon,
  ClockIcon,
  CpuIcon,
  DownloadIcon,
  EyeIcon,
  FingerprintIcon,
  FlaskConicalIcon,
  GaugeIcon,
  GitMergeIcon,
  KeyRoundIcon,
  LanguagesIcon,
  LayoutDashboardIcon,
  type LucideIcon,
  MessageSquareTextIcon,
  PaletteIcon,
  PenLineIcon,
  PlugIcon,
  PuzzleIcon,
  RadarIcon,
  SearchIcon,
  ServerIcon,
  SparklesIcon,
  SquarePenIcon,
  StoreIcon,
  UsersRoundIcon,
  VaultIcon,
} from "lucide-react";
import type { KeyboardEvent, Ref } from "react";
import { InputGroup, InputGroupAddon, InputGroupInput } from "@/components/ui/input-group";
import { Kbd } from "@/components/ui/kbd";

/** Each section's icon, by the section's id in the URL. */
const ICONS: Readonly<Record<string, LucideIcon>> = {
  backup: ArchiveIcon,
  capacity: GaugeIcon,
  experimental: FlaskConicalIcon,
  janitor: SparklesIcon,
  merge: GitMergeIcon,
  "mcp-servers": ServerIcon,
  plugins: PlugIcon,
  marketplaces: StoreIcon,
  skills: PuzzleIcon,
  panel: LayoutDashboardIcon,
  [TASK_PROMPTS]: MessageSquareTextIcon,
  voice: PenLineIcon,
  models: CpuIcon,
  roles: UsersRoundIcon,
  sessions: BotIcon,
  schedules: ClockIcon,
  scouts: RadarIcon,
  secrets: KeyRoundIcon,
  telemetry: ActivityIcon,
  upgrade: CircleArrowUpIcon,
  vigie: EyeIcon,
  vocabulary: LanguagesIcon,
};

/** The icon of the section with id `id`: a settings icon for one this map does not name yet. */
export function sectionIcon(id: string): LucideIcon {
  return ICONS[id] ?? SquarePenIcon;
}

/** The icon of each entry past the payload's sections, drawn by the page itself. */
const PERSONAL_ICONS: Readonly<Record<(typeof PERSONAL_IDS)[number], LucideIcon>> = {
  appearance: PaletteIcon,
  install: DownloadIcon,
  passkeys: FingerprintIcon,
  reading: BookOpenTextIcon,
  vault: VaultIcon,
};

function Entry({
  id,
  icon: Icon,
  title,
  current,
  phone,
  onPick,
  count,
  alert,
}: {
  readonly id: string;
  readonly icon: LucideIcon;
  readonly title: string;
  readonly current: boolean;
  readonly phone: boolean;
  readonly onPick: () => void;
  readonly count?: number | undefined;
  readonly alert?: string | undefined;
}) {
  return (
    <button
      aria-current={current ? "page" : undefined}
      data-section={id}
      className={cn(
        "flex h-8 w-full items-center gap-2.5 rounded-sm px-2 text-left text-sm outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:h-11",
        current &&
          "bg-sidebar-accent font-medium text-sidebar-accent-foreground rounded-l-none shadow-[inset_2px_0_0_var(--primary)] hover:bg-sidebar-accent",
      )}
      onClick={onPick}
      type="button"
    >
      <Icon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
      <span className="min-w-0 flex-1 truncate">{title}</span>
      {alert === undefined ? null : (
        <span className="flex shrink-0 text-muted-foreground">
          <CircleAlertIcon aria-hidden="true" className="size-3.5" />
          <span className="sr-only">, {alert}</span>
        </span>
      )}
      {count === undefined || count === 0 ? null : (
        <span className="text-2xs text-primary tabular-nums">
          <span className="sr-only">, </span>
          {count}
          <span className="sr-only"> changed</span>
        </span>
      )}
      {phone ? (
        <ChevronRightIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
      ) : null}
    </button>
  );
}

function GroupLabel({ children }: { readonly children: string }) {
  return (
    <p className="px-2 pt-3 pb-1 font-semibold text-subtle-foreground text-2xs uppercase tracking-[0.08em] before:text-primary before:content-['#_'_/_'']">
      {children}
    </p>
  );
}

export function SettingsNav({
  sections,
  changed,
  current,
  query,
  onQuery,
  onPick,
  onSearchKey,
  searchRef,
  phone = false,
  entries = true,
}: {
  readonly sections: readonly SettingsSection[];
  /** How many visible rows differ from their default: the Changed entry shows while it is not 0. */
  readonly changed: number;
  /** The section shown; null while a search runs. */
  readonly current: string | null;
  readonly query: string;
  readonly onQuery: (q: string) => void;
  readonly onPick: (id: string) => void;
  readonly onSearchKey?: (event: KeyboardEvent<HTMLInputElement>) => void;
  readonly searchRef?: Ref<HTMLInputElement>;
  readonly phone?: boolean;
  /** False draws the search alone: a phone's search results take the screen under it. */
  readonly entries?: boolean;
}) {
  const byTab = new Map<string, SettingsSection[]>();
  for (const s of sections) {
    byTab.set(s.tab.label, [...(byTab.get(s.tab.label) ?? []), s]);
  }
  return (
    <nav aria-label="Settings sections" className="flex flex-col">
      <InputGroup className="mb-1 bg-background">
        <InputGroupAddon>
          <SearchIcon aria-hidden="true" />
        </InputGroupAddon>
        <InputGroupInput
          aria-keyshortcuts="/"
          aria-label="Search settings"
          onChange={(e) => onQuery(e.target.value)}
          onKeyDown={onSearchKey}
          placeholder="Search settings"
          ref={searchRef}
          type="search"
          value={query}
        />
        <InputGroupAddon align="inline-end" className="hidden pointer-fine:flex">
          <Kbd aria-hidden="true">/</Kbd>
        </InputGroupAddon>
      </InputGroup>
      {!entries || changed === 0 ? null : (
        <div className="pt-2">
          <Entry
            count={changed}
            current={current === CHANGED}
            id={CHANGED}
            icon={SquarePenIcon}
            onPick={() => onPick(CHANGED)}
            phone={phone}
            title="Changed"
          />
        </div>
      )}
      {(entries ? [...byTab] : []).map(([tab, inTab]) => (
        <div className="flex flex-col gap-0.5" key={tab}>
          <GroupLabel>{tab}</GroupLabel>
          {inTab.map((s) => (
            <Entry
              alert={s.alert}
              count={s.changed}
              current={current === s.id}
              id={s.id}
              icon={sectionIcon(s.id)}
              key={s.id}
              onPick={() => onPick(s.id)}
              phone={phone}
              title={s.title}
            />
          ))}
          {PERSONAL_IDS.filter((id) => OWN_TAB[id] === tab).map((id) => (
            <Entry
              current={current === id}
              icon={PERSONAL_ICONS[id]}
              id={id}
              key={id}
              onPick={() => onPick(id)}
              phone={phone}
              title={OWN_PANES[id]?.title ?? id}
            />
          ))}
        </div>
      ))}
      {entries ? (
        <div className="flex flex-col gap-0.5">
          <GroupLabel>Personal</GroupLabel>
          {PERSONAL_IDS.filter((id) => OWN_TAB[id] === undefined).map((id) => (
            <Entry
              current={current === id}
              icon={PERSONAL_ICONS[id]}
              id={id}
              key={id}
              onPick={() => onPick(id)}
              phone={phone}
              title={OWN_PANES[id]?.title ?? id}
            />
          ))}
        </div>
      ) : null}
    </nav>
  );
}
