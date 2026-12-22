/**
 * Settings' skills: every skill a session loads, turned-off ones included, each with where it comes from. A switch
 * turns a skill on or off for the sessions started after it; the list filters by source and by words. Adding a skill is
 * omp's own, named under the list; the marketplaces skills come from are Settings → Integrations → Marketplaces'.
 */

import type { Skill } from "@overlord/api/client/types.gen";
import { useSkillMarketplaceCount } from "@overlord/core/settings/marketplaces";
import {
  ALL_SOURCES,
  BUILT_IN_SKILLS,
  shownSkills,
  toSwitch,
  useSkillsPage,
} from "@overlord/core/settings/skills";
import { useState } from "react";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/atoms/Select";
import { Switch } from "@/components/atoms/Switch";
import { Tip } from "@/components/atoms/Tooltip";
import { Callout } from "@/components/molecules/Callout";
import { ManageMarketplaces } from "./MarketplacesPane";
import { ROW_LIST } from "./Row";

/** The filter over the skills: a source, words, and the switch of every shown skill at once. */
function SkillsFilter({
  busy,
  sources,
  source,
  onSource,
  query,
  onQuery,
  shown,
  onAll,
}: {
  readonly busy: boolean;
  readonly sources: readonly string[];
  readonly source: string;
  readonly onSource: (source: string) => void;
  readonly query: string;
  readonly onQuery: (query: string) => void;
  readonly shown: readonly Skill[];
  readonly onAll: (names: string[], enabled: boolean) => void;
}) {
  const options = [
    { label: "All sources", value: ALL_SOURCES },
    ...sources.map((s) => ({ label: s, value: s })),
    { label: "Built in", value: BUILT_IN_SKILLS },
  ];
  const toOn = toSwitch(shown, true);
  const toOff = toSwitch(shown, false);
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Input
        aria-label="Filter skills"
        className="min-w-40 flex-1"
        onChange={(e) => onQuery(e.target.value)}
        placeholder="Filter by name or description"
        type="search"
        value={query}
      />
      <Select
        items={options}
        onValueChange={(value) => onSource(value ?? ALL_SOURCES)}
        value={source}
      >
        <SelectTrigger aria-label="Source" className="w-44 max-w-full">
          <SelectValue className="min-w-0">
            {(value: string | null) => (
              <span className="truncate">
                {options.find((o) => o.value === value)?.label ?? value}
              </span>
            )}
          </SelectValue>
        </SelectTrigger>
        <SelectContent>
          {options.map((o) => (
            <SelectItem key={o.value} value={o.value}>
              {o.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <Button
        aria-label={`Turn on the ${toOn.length} shown skills that are off`}
        disabled={busy || toOn.length === 0}
        onClick={() => onAll(toOn, true)}
        size="dense"
        variant="outline"
      >
        All on
      </Button>
      <Button
        aria-label={`Turn off the ${toOff.length} shown skills that are on`}
        disabled={busy || toOff.length === 0}
        onClick={() => onAll(toOff, false)}
        size="dense"
        variant="outline"
      >
        All off
      </Button>
    </div>
  );
}

/** One skill: its name and one line of its description, its source, then its switch. */
function SkillRow({
  skill,
  busy,
  onEnabled,
}: {
  readonly skill: Skill;
  readonly busy: boolean;
  readonly onEnabled: (enabled: boolean) => void;
}) {
  return (
    <li className="flex items-center gap-3 px-4 py-3 text-sm">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span
          className={
            skill.enabled ? "truncate font-medium" : "truncate font-medium text-muted-foreground"
          }
        >
          {skill.name}
        </span>
        {skill.description === "" ? null : (
          <Tip text={skill.description}>
            <span className="truncate text-muted-foreground text-xs">{skill.description}</span>
          </Tip>
        )}
      </div>
      <Badge className="max-w-32 shrink-0 truncate" variant="secondary">
        {skill.source ?? "Built in"}
      </Badge>
      <Switch
        aria-label={`${skill.name} on`}
        checked={skill.enabled}
        disabled={busy}
        onCheckedChange={onEnabled}
      />
    </li>
  );
}

export function Skills({ onSection }: { readonly onSection: (id: string) => void }) {
  const page = useSkillsPage();
  const { busy, dropped, failure, skills } = page;
  const fromMarketplaces = useSkillMarketplaceCount(skills);
  const [source, setSource] = useState(ALL_SOURCES);
  const [query, setQuery] = useState("");
  const shown = skills === undefined ? [] : shownSkills(skills, source, query);
  const sourceNames = [
    ...new Set(
      (skills ?? []).flatMap((s) =>
        s.source === null || s.source === undefined ? [] : [s.source],
      ),
    ),
  ].sort();
  return (
    <div className="flex flex-col gap-3">
      <p className="max-w-measure text-pretty text-muted-foreground text-sm">
        Skills come from omp: its marketplaces, the cross-agent folder <code>~/.agents/skills</code>
        , and its built-in skills. Turn off a skill you do not want; a change reaches the sessions
        started from now on. Add a skill with <code>npx skills add</code> (into{" "}
        <code>~/.agents/skills</code>), a marketplace or <code>omp skill install</code>; it appears
        here after the next read. Keep a skill a role needs in Roles, under the role's Access.
      </p>
      <ManageMarketplaces count={fromMarketplaces} onSection={onSection} />
      {dropped.length === 0 ? null : (
        <Callout
          onDismiss={{ dismiss: page.dismissDropped, label: "Dismiss the dropped skill entries" }}
          title="Role skill entries dropped"
          tone="fault"
        >
          <p>
            Skill sources no longer exist, and these role entries named one omp does not know, so
            they were removed and the role no longer follows them. List skill names in Roles, under
            the role's Access, instead.
          </p>
          <ul aria-label="Dropped skill entries" className="list-disc pl-4">
            {dropped.map((d) => (
              <li key={`${d.workspace}/${d.setting}/${d.entry}`}>
                <code>{d.entry}</code> in <code>{d.setting}</code> of <code>{d.workspace}</code>
              </li>
            ))}
          </ul>
        </Callout>
      )}
      {failure === null ? null : (
        <Callout title="Not done" tone="fault">
          {failure}
        </Callout>
      )}
      {page.readError !== null ? (
        <Callout title="Skills not read" tone="fault">
          {page.readError}
        </Callout>
      ) : skills === undefined ? (
        <p className="text-muted-foreground text-sm">Reading the skills…</p>
      ) : skills.length === 0 ? (
        <p className="text-muted-foreground text-sm">
          No skill yet: add one with <code>npx skills add</code> or <code>omp skill install</code>.
        </p>
      ) : (
        <div className="flex flex-col gap-2">
          <SkillsFilter
            busy={busy}
            onAll={page.setEnabled}
            onQuery={setQuery}
            onSource={setSource}
            query={query}
            shown={shown}
            source={source}
            sources={sourceNames}
          />
          {shown.length === 0 ? (
            <p className="text-muted-foreground text-sm">No skill matches the filter.</p>
          ) : (
            <ul aria-label="Skills" className={ROW_LIST}>
              {shown.map((skill) => (
                <SkillRow
                  busy={busy}
                  key={`${skill.source ?? ""}/${skill.name}`}
                  onEnabled={(enabled) => page.setEnabled([skill.name], enabled)}
                  skill={skill}
                />
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}
