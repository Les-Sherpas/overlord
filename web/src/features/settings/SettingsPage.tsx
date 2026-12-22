/**
 * The settings, as a page in the shell: a column of the search and the sections beside a pane with one section's rows.
 * On a phone the page is the section list first, then one section with a way back. The open section and the search
 * live in the URL (`/settings?section=merge&q=lane`), which the route reads and writes; the search field is the page's
 * own, so a URL that lags never overwrites a keystroke. Every section stays mounted, so a half-typed field survives a
 * switch. One polite status region says how many settings a search matches and when a write landed.
 */

import type { SettingRow, Settings } from "@overlord/api/client/types.gen";
import { SETTLE_MS, useSettledAnnounce } from "@overlord/core/announce";
import { Announce } from "@overlord/core/settings/announce";
import { MainModel } from "@overlord/core/settings/control";
import { plainRow, type Shown } from "@overlord/core/settings/rows";
import type { SearchResult } from "@overlord/core/settings/search";
import {
  bySection,
  CHANGED,
  type SettingsSection,
  sectionId,
} from "@overlord/core/settings/sections";
import { useSettingsLocation, useSettingsPage } from "@overlord/core/settings/settingsPage";
import { cn } from "cn";
import { ChevronLeftIcon, ChevronRightIcon } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useHotkeys } from "react-hotkeys-hook";
import { Button } from "@/components/atoms/Button";
import { Kbd } from "@/components/atoms/Kbd";
import { Callout } from "@/components/molecules/Callout";
import { PageHeader } from "@/components/organisms/PageHeader";
import { CatsSection } from "@/features/cats/CatsSection";
import { ReadingSection } from "@/features/reading/ReadingSection";
import { ThemeSection } from "@/features/theme/ThemeSection";
import { useAnnouncer } from "@/lib/announce";
import { singleKey } from "@/lib/keys";
import { useIsMobile } from "@/lib/useIsMobile";
import { InstallApp } from "./InstallApp";
import { PartList } from "./PartList";
import { FOCUSABLE } from "./Row";
import type { Reveal } from "./roles/RolesPane";
import { SectionPane } from "./SectionPane";
import { SettingsNav, sectionIcon } from "./SettingsNav";
import { VaultPane } from "./VaultPane";

function shownOf(rows: readonly SettingRow[]): Shown[] {
  return rows.map((row) => ({ row: plainRow(row) }));
}

export function SettingsPage({
  project,
  section,
  query,
  onSection,
  onQuery,
}: {
  readonly project: string;
  /** The open section's id; `""` the page's start. */
  readonly section: string;
  /** The search in the URL: read when the page opens. */
  readonly query: string;
  readonly onSection: (id: string) => void;
  readonly onQuery: (q: string) => void;
}) {
  const location = useSettingsLocation({ onQuery, onSection, query, section, settleMs: SETTLE_MS });
  return (
    <Body
      clearQuery={location.clearQuery}
      onSection={location.pick}
      project={project}
      section={location.picked}
      setQuery={location.setQuery}
      typed={location.typed}
    />
  );
}

/** Opens the row's fold, focuses its control and scrolls the row into view. */
function openRow(section: string, row: string): (() => void) | undefined {
  const pane = document.getElementById(`settings-pane-${section}`);
  if (pane === null || pane.hidden) {
    return;
  }
  const el = pane.querySelector<HTMLElement>(`[data-setting="${CSS.escape(row)}"]`);
  if (el === null) {
    return;
  }
  const fold = el
    .closest('[data-slot="collapsible"]')
    ?.querySelector<HTMLElement>(':scope > [data-slot="collapsible-trigger"]');
  if (fold?.getAttribute("aria-expanded") === "false") {
    flushSync(() => fold.click());
  }
  // The row's own control box, the first in it: a lane's rows follow its own, and its name is a button too.
  const focus = el.matches('[tabindex="-1"]')
    ? el
    : el.querySelector("[data-control]")?.querySelector<HTMLElement>(FOCUSABLE);
  focus?.focus({ preventScroll: true });
  const panel = el.closest<HTMLElement>('[data-slot="collapsible-content"]');
  const scroll = () => {
    if (!pane.hidden) {
      el.scrollIntoView?.({ block: "center" });
    }
  };
  if (
    panel === null ||
    panel.clientHeight >= panel.scrollHeight ||
    typeof ResizeObserver === "undefined"
  ) {
    scroll();
    return;
  }
  // Scrolling into an expanding fold can clamp to the old scroll range, leaving the focused row offscreen.
  const resized = new ResizeObserver(() => {
    if (pane.hidden || panel.clientHeight >= panel.scrollHeight) {
      resized.disconnect();
      scroll();
    }
  });
  resized.observe(panel);
  return () => resized.disconnect();
}

/** Commits any tab change (Roles) before opening, scrolling and focusing the requested row. */
function useRowReveal() {
  const [revealed, setRevealed] = useState<(Reveal & { readonly section: string }) | null>(null);
  const reveal = useCallback((section: string, row: string) => {
    setRevealed((last) => ({ row, section, seq: (last?.seq ?? 0) + 1 }));
  }, []);
  useEffect(() => {
    if (revealed === null) {
      return;
    }
    // Finish after screen focus, outside React's commit, so opening a fold can flush its contents
    // before we scroll and focus the destination.
    let active = true;
    let stop: (() => void) | undefined;
    queueMicrotask(() => {
      if (active) {
        stop = openRow(revealed.section, revealed.row);
      }
    });
    return () => {
      active = false;
      stop?.();
    };
  }, [revealed]);
  return { reveal, revealed };
}

/**
 * On a phone, where the list and a section are two screens: a switch starts the new screen at its top, a section with
 * its heading focused, the list with focus back on the entry of the section left. `screen`: the section shown, `""`
 * the list; null off a phone. Returns the heading's ref.
 */
function usePhoneScreenFocus(screen: string | null) {
  const headingRef = useRef<HTMLHeadingElement>(null);
  const last = useRef(screen);
  useEffect(() => {
    const left = last.current;
    last.current = screen;
    if (screen === null || left === null || left === screen) {
      return;
    }
    document.getElementById("page")?.scrollTo?.({ top: 0 });
    if (screen === "") {
      document.querySelector<HTMLElement>(`[data-section="${CSS.escape(left)}"]`)?.focus();
    } else {
      headingRef.current?.focus({ preventScroll: true });
    }
  }, [screen]);
  return headingRef;
}

function Body({
  project,
  section,
  typed,
  setQuery,
  clearQuery,
  onSection,
}: {
  readonly project: string;
  readonly section: string;
  readonly typed: string;
  readonly setQuery: (q: string) => void;
  readonly clearQuery: () => void;
  readonly onSection: (id: string) => void;
}) {
  const phone = useIsMobile();
  const searchRef = useRef<HTMLInputElement>(null);
  const [status, announce] = useAnnouncer();
  const { reveal, revealed } = useRowReveal();
  const page = useSettingsPage({
    clearQuery,
    onSection,
    phone,
    project,
    reveal,
    section,
    typed,
  });
  const { changed, current, data, found, pane, searching, sections } = page;
  useSettledAnnounce(page.said, announce);
  // `/` focuses the search while the owner keeps one-key shortcuts on, unless the reader types in a field.
  useHotkeys(
    "/",
    (event) => {
      event.preventDefault();
      searchRef.current?.focus();
    },
    { enabled: singleKey, ignoreModifiers: true, useKey: true },
  );

  const headingRef = usePhoneScreenFocus(page.screen);
  return (
    // The page fills the page area: below its head the column and the pane's rows scroll on their own, so the column
    // and the pane's footer stay in view down a long section; on a phone the page area scrolls as one. Both scrollers
    // are `relative`, so what is laid out absolutely inside them (an `sr-only` label) scrolls with them.
    <div className="-mb-4 flex min-h-[calc(100%+1rem)] flex-col text-sm md:h-[calc(100%+1rem)] md:min-h-0">
      {/* On a phone a section's way back to the list rides in the sticky bar, in view down a long section. */}
      <PageHeader
        title="Settings"
        {...(phone && current !== null
          ? { back: { label: "All settings", onBack: page.back } }
          : {})}
      />
      <Announce.Provider value={announce}>
        <MainModel.Provider value={page.mainModel}>
          <p aria-live="polite" className="sr-only" role="status">
            {status}
          </p>
          <div className="-mx-4 flex min-h-0 flex-1 max-md:flex-col">
            {page.listing ? (
              <div
                className={cn(
                  "relative flex shrink-0 flex-col gap-3 overflow-y-auto bg-sidebar px-4 py-3",
                  phone ? "w-full" : "w-60 border-r",
                )}
              >
                <SettingsNav
                  changed={changed.length}
                  current={searching ? null : current}
                  onPick={page.pick}
                  onQuery={setQuery}
                  onSearchKey={page.onSearchKey}
                  entries={!(phone && searching)}
                  phone={phone}
                  query={typed}
                  searchRef={searchRef}
                  sections={sections}
                />
              </div>
            ) : null}
            <section
              aria-label="Settings pane"
              className={cn("flex min-h-0 min-w-0 flex-1 flex-col", page.showPane ? "" : "hidden")}
            >
              <div className="relative min-h-0 flex-1 md:overflow-y-auto">
                <header className="flex items-start gap-2 px-4 pt-4 pb-4 max-md:pt-3">
                  {phone && current === null ? (
                    <Button
                      aria-label="All settings"
                      className="-ml-2"
                      onClick={page.back}
                      size="control"
                      iconOnly
                      variant="ghost"
                    >
                      <ChevronLeftIcon />
                    </Button>
                  ) : null}
                  <div className="flex min-w-0 flex-1 flex-col gap-1">
                    <h2
                      className="rounded-sm font-semibold text-lg leading-tight outline-none before:mr-2 before:text-primary before:content-['##'_/_''] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                      ref={headingRef}
                      tabIndex={-1}
                    >
                      {pane.heading}
                    </h2>
                    {pane.lead === "" ? null : (
                      <p className="text-pretty font-sans text-muted-foreground text-sm">
                        {pane.lead}
                      </p>
                    )}
                    {pane.alert === undefined ? null : (
                      <Callout className="mt-1" title="Needs attention" tone="fault">
                        {pane.alert}
                      </Callout>
                    )}
                  </div>
                </header>
                <div className="px-4 pb-5">
                  <Panes
                    changed={changed}
                    current={current}
                    data={data}
                    error={page.error}
                    found={found}
                    onOpenAt={page.openAt}
                    onSection={page.pick}
                    project={project}
                    retry={page.retry}
                    reveal={revealed}
                    searching={searching}
                    sections={sections}
                    clearQuery={clearQuery}
                    typed={typed}
                  />
                </div>
              </div>
              {phone ? null : (
                <footer className="flex shrink-0 items-center gap-4 border-t bg-sidebar px-4 py-1.5 text-2xs text-muted-foreground">
                  <span className="flex items-center gap-1">
                    <Kbd>⌘</Kbd>
                    <Kbd>,</Kbd>
                    opens the settings from any page
                  </span>
                  <span>Changes save as you make them</span>
                </footer>
              )}
            </section>
          </div>
        </MainModel.Provider>
      </Announce.Provider>
    </div>
  );
}

function Panes({
  data,
  error,
  retry,
  sections,
  changed,
  current,
  searching,
  found,
  typed,
  project,
  onOpenAt,
  onSection,
  clearQuery,
  reveal,
}: {
  readonly reveal: Reveal | null;
  readonly data: Settings | undefined;
  readonly error: string | null;
  readonly retry: () => void;
  readonly sections: readonly SettingsSection[];
  readonly changed: readonly SettingRow[];
  readonly current: string | null;
  readonly searching: boolean;
  readonly found: SearchResult | null;
  readonly typed: string;
  readonly project: string;
  readonly onOpenAt: (section: string, row: string) => void;
  readonly onSection: (id: string) => void;
  readonly clearQuery: () => void;
}) {
  // A failed re-read keeps the last settings read: the panes stay mounted under the error, half-typed fields and all.
  const failed =
    error === null ? null : (
      <Callout className={cn(data !== undefined && "mb-4")} title="Settings not read" tone="fault">
        <p>{error}</p>
        <Button className="mt-2" onClick={retry} size="dense" variant="outline">
          Try again
        </Button>
      </Callout>
    );
  if (data === undefined) {
    return failed ?? <p className="text-muted-foreground text-sm">Reading the settings…</p>;
  }
  const shown = (id: string) => !searching && current === id;
  return (
    <>
      {failed}
      {searching && found !== null ? (
        <Results
          found={found}
          onOpenAt={onOpenAt}
          project={project}
          typed={typed}
          clearQuery={clearQuery}
        />
      ) : null}
      {shown(CHANGED) ? (
        changed.length === 0 ? (
          <p className="text-muted-foreground text-sm">Nothing differs from its default.</p>
        ) : (
          <Grouped onOpenAt={onOpenAt} project={project} rows={changed} />
        )
      ) : null}
      {sections.map((s) => (
        <section aria-label={s.title} hidden={!shown(s.id)} id={`settings-pane-${s.id}`} key={s.id}>
          <SectionPane
            group={s.group}
            onOpenAt={onOpenAt}
            onSection={onSection}
            project={project}
            reveal={reveal}
          />
        </section>
      ))}
      {/* Mounted only while shown: it reads the vault every 15 s. */}
      {shown("vault") ? (
        <section aria-label="Vault">
          <VaultPane />
        </section>
      ) : null}
      <section aria-label="Appearance" hidden={!shown("appearance")}>
        <ThemeSection />
        <div className="mt-4 border-t pt-4">
          <CatsSection />
        </div>
      </section>
      <section aria-label="Reading" hidden={!shown("reading")}>
        <ReadingSection />
      </section>
      <section aria-label="Install app" hidden={!shown("install")}>
        <InstallApp />
      </section>
    </>
  );
}

/** Rows under their section's name, which opens that section at its first row. */
function Grouped({
  rows,
  project,
  onOpenAt,
}: {
  readonly rows: readonly SettingRow[];
  readonly project: string;
  readonly onOpenAt: (section: string, row: string) => void;
}) {
  return (
    <div className="flex flex-col gap-5">
      {bySection(rows).map(([title, inSection]) => {
        const Icon = sectionIcon(sectionId(title));
        const first = inSection[0]?.id ?? "";
        return (
          <div className="flex flex-col gap-2" key={title}>
            <h3>
              <Button
                className="gap-1.5 rounded-md px-1 font-medium text-xs pointer-coarse:min-h-11"
                onClick={() => onOpenAt(sectionId(title), first)}
                size="flush"
                variant="subtle"
              >
                <Icon aria-hidden="true" className="size-3.5" />
                {title}
                <ChevronRightIcon aria-hidden="true" className="size-3.5" />
              </Button>
            </h3>
            <PartList project={project} quietAsk={false} shown={shownOf(inSection)} />
          </div>
        );
      })}
    </div>
  );
}

function Results({
  found,
  typed,
  project,
  onOpenAt,
  clearQuery,
}: {
  readonly found: SearchResult;
  readonly typed: string;
  readonly project: string;
  readonly onOpenAt: (section: string, row: string) => void;
  readonly clearQuery: () => void;
}) {
  if (found.total === 0) {
    return (
      <div className="flex flex-wrap items-center gap-2">
        <p className="text-muted-foreground text-sm">No setting matches “{typed.trim()}”.</p>
        <Button onClick={clearQuery} size="dense" variant="outline">
          Clear the search
        </Button>
      </div>
    );
  }
  return (
    <Grouped onOpenAt={onOpenAt} project={project} rows={found.groups.flatMap((g) => g.rows)} />
  );
}
