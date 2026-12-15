/**
 * The rail's head, on the header line: the brand mark, the workspace's name with the product's under it and, at its
 * outer edge, the control that folds the rail. Folded to the icon rail the head keeps the mark alone, and the mark
 * unfolds the rail. It is identity, not a link: the way home is the rail's first item.
 */
import { PanelLeftCloseIcon } from "lucide-react";
import { HEADER_BAR, HEADER_INSET } from "@/components/page/PageHeader";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { useSidebar } from "@/components/ui/sidebar";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

/** The `SidebarHeader` the zone sits in: on the header line, one row; folded to the icon rail, the mark centred. */
export const RAIL_HEAD = `p-0 ${HEADER_BAR} ${HEADER_INSET} shrink-0 flex-row items-center gap-2 group-data-[collapsible=icon]:justify-center group-data-[collapsible=icon]:px-0`;

/**
 * The product's name. Not a vocabulary term: a workspace renames its main session, its tickets and its sessions, never the
 * product it runs on.
 */
export const PRODUCT_NAME = "overlord";

/** The brand mark: the product's initial on a primary square, beside its name wherever the product names itself. */
export function BrandMark({ size = "md" }: { readonly size?: "sm" | "md" }) {
  return (
    <div
      aria-hidden="true"
      className={`flex shrink-0 items-center justify-center rounded-sm bg-primary font-mono font-semibold tracking-tighter text-primary-foreground ${size === "sm" ? "size-6 text-xs" : "size-8 text-sm"}`}
    >
      {"›_"}
    </div>
  );
}

/** Borderless, like the phone's menu button: the head's controls stay quiet beside its identity. */
const BARE = "border-transparent bg-transparent";

export function BrandZone({
  project,
  workspace,
}: {
  /** The workspace key: the name that stands in while the workspace has none, and the head's tooltip when it has one. */
  readonly project: string;
  /** The workspace's name; null while it has none, and its key stands in. */
  readonly workspace: string | null | undefined;
}) {
  const { isMobile, state } = useSidebar();
  const folded = state === "collapsed" && !isMobile;
  const name = workspace ?? project;
  // The fold control keeps its place in the tree, folded or not: the same button stays focused across the fold.
  return (
    <>
      {folded ? null : (
        // The 4px gap sets the name on the rail's label column, as its items' 16px icon and 12px gap do.
        <div
          className="flex min-w-0 flex-1 items-center gap-1"
          title={workspace === null || workspace === undefined ? undefined : project}
        >
          <BrandMark size="sm" />
          <div className="grid min-w-0 text-left leading-tight">
            <span className="truncate text-sm font-semibold">{name}</span>
            <span className="truncate text-2xs text-muted-foreground">{PRODUCT_NAME}</span>
          </div>
        </div>
      )}
      <FoldControl folded={folded} name={name} />
    </>
  );
}

/** The head's toggle: at its outer edge while open, the mark itself while folded, the sheet's close on a phone. */
function FoldControl({ folded, name }: { readonly folded: boolean; readonly name: string }) {
  const { isMobile, toggleSidebar } = useSidebar();
  const label = isMobile ? "Close sidebar" : folded ? "Expand sidebar" : "Collapse sidebar";
  const control = (
    <Button
      aria-expanded={isMobile ? undefined : !folded}
      aria-keyshortcuts={isMobile ? undefined : "Meta+B"}
      aria-label={folded ? `${label}, ${name}` : label}
      className={folded ? BARE : `-mr-2 shrink-0 pointer-coarse:-mr-3.5 ${BARE}`}
      onClick={toggleSidebar}
      size="icon-header"
      variant="ghost"
    >
      {folded ? <BrandMark size="sm" /> : <PanelLeftCloseIcon />}
    </Button>
  );
  if (isMobile) {
    return control;
  }
  return (
    <Tooltip>
      <TooltipTrigger render={control} />
      <TooltipContent side={folded ? "right" : "bottom"}>
        {folded ? `${name} · ${label}` : label}
        <Kbd>⌘B</Kbd>
      </TooltipContent>
    </Tooltip>
  );
}
