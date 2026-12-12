import { SidebarTrigger } from "@/components/ui/sidebar";

/**
 * The rail's menu button on a phone, where the rail is a sheet and no page draws a top bar: every page puts it at the
 * head of its heading row. From `md` up the rail is always there and folds from its own head, so it hides.
 */
export function NavButton() {
  // Borderless, like the toolbar's icons beside it: one quiet row of controls, the title its only weight. The negative
  // margin sets its icon on the header's padding edge, at either height of a header control.
  return (
    <SidebarTrigger
      className="-ml-2 shrink-0 border-transparent bg-transparent md:hidden pointer-coarse:-ml-3.5"
      size="icon-header"
    />
  );
}
