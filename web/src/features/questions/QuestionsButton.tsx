import { useQuestionsWaiting } from "@overlord/core/questions/useQuestionsWaiting";
import { CircleQuestionMarkIcon } from "lucide-react";
import { HeaderIconButton } from "@/components/molecules/HeaderIconButton";
import { useDockOrNull } from "@/features/dock/DockProvider";

/**
 * The page head's Questions button, drawn by `PageHeader` at its outer edge on every page: a question mark and the
 * count of what waits on the owner (every open ask, every approval still waiting), on the warn triplet while any waits,
 * quiet and without a count at none. It toggles the dock's Questions tab, the one place an ask is answered: pressed, the
 * tab shows its list; pressed again, the dock goes back to what it showed. Every other place that names an ask opens
 * the tab at it (`openQuestionsAt`). Nothing outside the shell has a dock, so nothing is drawn there.
 */
export function QuestionsButton() {
  const dock = useDockOrNull();
  return dock === null ? null : <QuestionsToggle main={dock.main} project={dock.project} />;
}

function QuestionsToggle({
  main,
  project,
}: {
  readonly main: string | null;
  readonly project: string;
}) {
  const dock = useDockOrNull();
  const waiting = useQuestionsWaiting(project, main);
  if (dock === null || waiting === null) {
    return null;
  }
  const count = waiting.count;
  return (
    <HeaderIconButton
      aria-pressed={dock.visible && dock.active === "questions"}
      count={count}
      icon={<CircleQuestionMarkIcon aria-hidden="true" />}
      label={count > 0 ? `${count} ${waiting.label} waiting on you` : "Questions"}
      onClick={() => dock.readers.toggle("questions")}
      tooltip="Questions"
    />
  );
}
