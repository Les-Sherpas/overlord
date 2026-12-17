/**
 * Settings' skills: every skill a session loads, turned-off ones included, each with where it comes from. A switch
 * turns a skill on or off for the sessions started after it; the list filters by source and by words. Adding a skill is
 * omp's own, named under the list; the marketplaces skills come from are Settings → Integrations → Marketplaces'.
 */

import type { Skill } from "@overlord/api/client/types.gen";
import { MainModel } from "@overlord/core/settings/control";
import { useSkillMarketplaceCount } from "@overlord/core/settings/marketplaces";
import {
  ALL_SOURCES,
  BUILT_IN_SKILLS,
  shownSkills,
  toSwitch,
  useSkillsPage,
} from "@overlord/core/settings/skills";
import { word } from "@overlord/core/vocab";
import { type ReactNode, useContext, useState } from "react";
import { Callout } from "@/components/panel/Callout";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { ManageMarketplaces } from "./MarketplacesPane";
import { ROW_LIST } from "./Row";
import { skillsText } from "./Skills.i18n";

const code = (inner: ReactNode) => <code>{inner}</code>;

/** The filter over the skills: a source, words, and the switch of every shown skill at once. */
function SkillsFilter({
  sources,
  source,
  onSource,
  query,
  onQuery,
  shown,
  onAll,
}: {
  readonly sources: readonly string[];
  readonly source: string;
  readonly onSource: (source: string) => void;
  readonly query: string;
  readonly onQuery: (query: string) => void;
  readonly shown: readonly Skill[];
  readonly onAll: (names: string[], enabled: boolean) => void;
}) {
  const options = [
    { label: skillsText("allSources"), value: ALL_SOURCES },
    ...sources.map((s) => ({ label: s, value: s })),
    { label: skillsText("builtIn"), value: BUILT_IN_SKILLS },
  ];
  const toOn = toSwitch(shown, true);
  const toOff = toSwitch(shown, false);
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Input
        aria-label={skillsText("filter")}
        className="min-w-40 flex-1"
        onChange={(e) => onQuery(e.target.value)}
        placeholder={skillsText("filterPlaceholder")}
        type="search"
        value={query}
      />
      <Select
        items={options}
        onValueChange={(value) => onSource(value ?? ALL_SOURCES)}
        value={source}
      >
        <SelectTrigger aria-label={skillsText("source")} className="w-44 max-w-full">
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
        aria-label={skillsText("turnOn", { n: toOn.length })}
        disabled={toOn.length === 0}
        onClick={() => onAll(toOn, true)}
        size="sm"
        variant="outline"
      >
        {skillsText("allOn")}
      </Button>
      <Button
        aria-label={skillsText("turnOff", { n: toOff.length })}
        disabled={toOff.length === 0}
        onClick={() => onAll(toOff, false)}
        size="sm"
        variant="outline"
      >
        {skillsText("allOff")}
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
          <span className="truncate text-muted-foreground text-xs" title={skill.description}>
            {skill.description}
          </span>
        )}
      </div>
      <Badge className="max-w-32 shrink-0 truncate" variant="secondary">
        {skill.source ?? skillsText("builtIn")}
      </Badge>
      <Switch
        aria-label={skillsText("on", { name: skill.name })}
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
  const { vocab } = useContext(MainModel);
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
      <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
        {skillsText.rich("intro", { code, sessions: word(vocab, "session", { many: true }) })}
      </p>
      <ManageMarketplaces count={fromMarketplaces} onSection={onSection} />
      {dropped.length === 0 ? null : (
        <Callout
          onDismiss={{ dismiss: page.dismissDropped, label: skillsText("dismissDropped") }}
          title={skillsText("dropped")}
          tone="fault"
        >
          <p>{skillsText("droppedText")}</p>
          <ul aria-label={skillsText("droppedList")} className="list-disc pl-4">
            {dropped.map((d) => (
              <li key={`${d.workspace}/${d.setting}/${d.entry}`}>
                {skillsText.rich("droppedEntry", {
                  entry: <code>{d.entry}</code>,
                  setting: <code>{d.setting}</code>,
                  where: <code>{d.workspace}</code>,
                })}
              </li>
            ))}
          </ul>
        </Callout>
      )}
      {failure === null ? null : (
        <Callout title={skillsText("notDone")} tone="fault">
          {failure}
        </Callout>
      )}
      {page.readError !== null ? (
        <Callout title={skillsText("notRead")} tone="fault">
          {page.readError}
        </Callout>
      ) : skills === undefined ? (
        <p className="text-muted-foreground text-sm">{skillsText("reading")}</p>
      ) : skills.length === 0 ? (
        <p className="text-muted-foreground text-sm">{skillsText.rich("empty", { code })}</p>
      ) : (
        <div className="flex flex-col gap-2">
          <SkillsFilter
            onAll={page.setEnabled}
            onQuery={setQuery}
            onSource={setSource}
            query={query}
            shown={shown}
            source={source}
            sources={sourceNames}
          />
          {shown.length === 0 ? (
            <p className="text-muted-foreground text-sm">{skillsText("noMatch")}</p>
          ) : (
            <ul aria-label={skillsText("list")} className={ROW_LIST}>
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
