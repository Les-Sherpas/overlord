import { chantiersQuery } from "@overlord/api/chantiers/query";
import type { Chantier, ChantierStep } from "@overlord/api/client/types.gen";
import { addStep, stepKey, tickStep } from "@overlord/core/chantiers/tickStep";
import type { DashboardCard } from "@overlord/core/dashboard/cards";
import { useQueryClient } from "@tanstack/react-query";
import { cn } from "cn";
import { CheckIcon, CircleIcon } from "lucide-react";
import { useState } from "react";
import { usePanelActions } from "@/components/panel/actions";
import { ROW_FOCUS } from "@/components/panel/Section";
import {
  AnimatedItem,
  AnimatedList,
  type ListMotion,
  useListMotion,
} from "@/components/ui/animated-list";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { NATIVE_SELECT } from "@/components/ui/native-select";
import { Card } from "./Card";
import { dashboardText } from "./dashboard.i18n";

/** One open step: its check, its words (cut at three lines, a click opens them) and where it stands. */
function Step({
  chantier,
  onTick,
  step,
}: {
  readonly chantier: string;
  readonly onTick: (chantier: string, step: ChantierStep) => void;
  readonly step: ChantierStep;
}) {
  const [open, setOpen] = useState(false);
  return (
    <AnimatedItem
      as="li"
      className="group/step flex min-w-0 items-start gap-1"
      itemKey={stepKey(chantier, step)}
    >
      <Button
        aria-label={dashboardText("tick", { text: step.text })}
        className="shrink-0 border-transparent bg-transparent text-subtle-foreground hover:text-ok"
        onClick={() => onTick(chantier, step)}
        size="icon-xs"
        title={dashboardText("tickHint")}
        variant="ghost"
      >
        <CircleIcon aria-hidden="true" className="group-hover/step:hidden" />
        <CheckIcon aria-hidden="true" className="hidden group-hover/step:block" />
      </Button>
      <button
        aria-expanded={open}
        className={cn(
          ROW_FOCUS,
          "min-w-0 flex-1 py-0.5 text-left text-foreground text-xs/relaxed [overflow-wrap:anywhere]",
          !open && "line-clamp-3",
        )}
        onClick={() => setOpen(!open)}
        type="button"
      >
        {step.text}
      </button>
      {step.state === "doing" ? (
        <span className="shrink-0 py-0.5 text-2xs text-muted-foreground tabular-nums">
          {step.percent === undefined
            ? dashboardText("doing")
            : dashboardText("doingPercent", { percent: step.percent })}
        </span>
      ) : null}
    </AnimatedItem>
  );
}

function ChantierSteps({
  chantier,
  motion,
  onTick,
}: {
  readonly chantier: Chantier;
  readonly motion: ListMotion;
  readonly onTick: (chantier: string, step: ChantierStep) => void;
}) {
  return (
    <section aria-label={chantier.title} className="flex min-w-0 flex-col gap-1">
      <h3 className="flex min-w-0 items-baseline gap-1.5 font-semibold text-2xs text-muted-foreground uppercase tracking-[0.08em]">
        <span className="truncate">{chantier.title}</span>
        <span className="shrink-0 tabular-nums">{chantier.steps.length}</span>
      </h3>
      <AnimatedList as="ul" className="flex flex-col gap-0.5" motion={motion}>
        {chantier.steps.map((step) => (
          <Step
            chantier={chantier.title}
            key={stepKey(chantier.title, step)}
            onTick={onTick}
            step={step}
          />
        ))}
      </AnimatedList>
    </section>
  );
}

/**
 * The field that adds a step: its words, and the chantier it goes under (the default section first, added to the file
 * when missing). Enter adds it; the field empties at once and the toast says how it went.
 */
function NewStep({
  defaultSection,
  onAdd,
  titles,
}: {
  readonly defaultSection: string;
  readonly onAdd: (chantier: string, text: string) => void;
  readonly titles: readonly string[];
}) {
  const [text, setText] = useState("");
  const [chantier, setChantier] = useState(defaultSection);
  const choices = titles.includes(defaultSection) ? titles : [defaultSection, ...titles];
  return (
    <form
      className="flex min-w-0 flex-wrap gap-1.5 border-border-faint border-t pt-2"
      onSubmit={(event) => {
        event.preventDefault();
        const words = text.trim();
        if (words !== "") {
          onAdd(chantier, words);
          setText("");
        }
      }}
    >
      <Input
        aria-label={dashboardText("newStep")}
        className="min-w-40 flex-1 text-xs"
        onChange={(event) => setText(event.currentTarget.value)}
        placeholder={dashboardText("newStepPlaceholder")}
        value={text}
      />
      <select
        aria-label={dashboardText("chantierOfNewStep")}
        className={cn(NATIVE_SELECT, "w-auto max-w-40 text-xs")}
        onChange={(event) => setChantier(event.currentTarget.value)}
        value={chantier}
      >
        {choices.map((title) => (
          <option key={title} value={title}>
            {title}
          </option>
        ))}
      </select>
    </form>
  );
}

/**
 * The owner's chantiers (`chantiers.file`): the steps not done under their titles, and a field that adds one. A tick
 * moves the step's line to the done file, its row closes up, and the toast offers Undo; a step carrying
 * `[ticket:<slug>]` is ticked by overlordd once that ticket closes. The change stream's `chantiers` topic keeps the card
 * in step with the file whoever writes it.
 */
export function ChantiersCard({
  card,
  project,
}: {
  readonly card: Extract<DashboardCard, { readonly kind: "chantiers" }>;
  readonly project: string;
}) {
  const act = usePanelActions(project);
  const queryClient = useQueryClient();
  const motion = useListMotion();
  const refresh = () =>
    queryClient.invalidateQueries({ queryKey: chantiersQuery(project).queryKey });
  const tick = (chantier: string, step: ChantierStep) =>
    act(tickStep({ chantier, motion, project, refresh, step }));
  return (
    <Card card={card} title={dashboardText("chantiers")}>
      {card.error === null ? null : (
        <p className="text-muted-foreground text-xs">
          {dashboardText("cantReadChantiers", { error: card.error })}
        </p>
      )}
      {card.chantiers.map((chantier) => (
        <ChantierSteps chantier={chantier} key={chantier.title} motion={motion} onTick={tick} />
      ))}
      {card.error === null && card.chantiers.length === 0 ? (
        <p className="text-muted-foreground text-xs">{dashboardText("nothingLeft")}</p>
      ) : null}
      {card.error === null ? (
        <NewStep
          defaultSection={card.defaultSection}
          onAdd={(chantier, text) => act(addStep({ chantier, project, refresh, text }))}
          titles={card.titles}
        />
      ) : null}
    </Card>
  );
}
