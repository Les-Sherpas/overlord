import { useQuestionItems } from "../questions/useQuestionItems";
import type { DashboardItem } from "./items";
import { useCardItems } from "./useCardItems";

/** Everything the user can cite with `%`: the questions and approvals waiting on them, then the dashboard's cards. */
export function useDashboardItems(project: string, main: string | null): readonly DashboardItem[] {
  const waiting = useQuestionItems(project, main);
  const cards = useCardItems(project);
  return [...waiting, ...cards];
}
