import { mergeProps } from "@base-ui/react/merge-props";
import { useRender } from "@base-ui/react/use-render";
import {
  clampRailWidth,
  RAIL_WIDTH_KEY,
  RAIL_WIDTH_MAX_PX,
  RAIL_WIDTH_MIN_PX,
} from "@overlord/core/shell/railWidth";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "cn";
import { PanelLeftIcon } from "lucide-react";
import * as React from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useIsMobile } from "@/components/ui/use-mobile";
import { useStoredSizes } from "@/lib/storage";
import { kitText } from "../kit.i18n";

const SIDEBAR_COOKIE_NAME = "sidebar_state";
const SIDEBAR_COOKIE_MAX_AGE = 60 * 60 * 24 * 7;
const SIDEBAR_WIDTH_MOBILE = "18rem";
/**
 * The icon rail is one item wide plus its two insets: the width follows the item's height, so a finger's 40px item makes
 * a 56px rail, never a square squeezed inside a fixed 48px.
 */
// i18n-ignore: CSS value
const SIDEBAR_WIDTH_ICON = "calc(var(--rail-item-h) + var(--rail-inset) * 2)";
const SIDEBAR_KEYBOARD_SHORTCUT = "b";

/** The rail's last collapse state, `undefined` when the cookie records none. */
function readSidebarCookie(): boolean | undefined {
  if (typeof document === "undefined") return undefined;
  const match = document.cookie.match(new RegExp(`(?:^|; )${SIDEBAR_COOKIE_NAME}=(true|false)`));
  return match?.[1] === undefined ? undefined : match[1] === "true";
}

type SidebarContextProps = {
  state: "expanded" | "collapsed";
  open: boolean;
  setOpen: (open: boolean) => void;
  openMobile: boolean;
  setOpenMobile: (open: boolean) => void;
  isMobile: boolean;
  toggleSidebar: () => void;
};

const SidebarContext = React.createContext<SidebarContextProps | null>(null);

function useSidebar() {
  const context = React.useContext(SidebarContext);
  if (!context) {
    throw new Error("useSidebar must be used within a SidebarProvider.");
  }

  return context;
}

/** The rail's width in pixels and its setter: `persist: false` draws a drag in progress, `true` keeps it for reloads. */
type RailWidth = {
  width: number;
  resize: (px: number, persist: boolean) => void;
  setResizing: (resizing: boolean) => void;
};

/** Apart from `SidebarContext`: a drag changes the width every frame, and only the handle reads it. */
const RailWidthContext = React.createContext<RailWidth | null>(null);

function SidebarProvider({
  defaultOpen = true,
  open: openProp,
  onOpenChange: setOpenProp,
  className,
  style,
  children,
  ...props
}: React.ComponentProps<"div"> & {
  defaultOpen?: boolean;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const isMobile = useIsMobile();
  const [openMobile, setOpenMobile] = React.useState(false);

  // This is the internal state of the sidebar.
  // We use openProp and setOpenProp for control from outside the component.
  const [_open, _setOpen] = React.useState(() => readSidebarCookie() ?? defaultOpen);
  const open = openProp ?? _open;
  const setOpen = React.useCallback(
    (value: boolean | ((value: boolean) => boolean)) => {
      const openState = typeof value === "function" ? value(open) : value;
      if (setOpenProp) {
        setOpenProp(openState);
      } else {
        _setOpen(openState);
      }

      // This sets the cookie to keep the sidebar state.
      // i18n-ignore: cookie attributes
      document.cookie = `${SIDEBAR_COOKIE_NAME}=${openState}; path=/; max-age=${SIDEBAR_COOKIE_MAX_AGE}`;
    },
    [setOpenProp, open],
  );

  // Helper to toggle the sidebar.
  const toggleSidebar = React.useCallback(
    () => (isMobile ? setOpenMobile((open) => !open) : setOpen((open) => !open)),
    [isMobile, setOpen, setOpenMobile],
  );

  // Adds a keyboard shortcut to toggle the sidebar.
  React.useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName))
      ) {
        return;
      }
      if (event.key === SIDEBAR_KEYBOARD_SHORTCUT && (event.metaKey || event.ctrlKey)) {
        event.preventDefault();
        toggleSidebar();
      }
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [toggleSidebar]);

  // We add a state so that we can do data-state="expanded" or "collapsed".
  // This makes it easier to style the sidebar with Tailwind classes.
  const state = open ? "expanded" : "collapsed";

  const contextValue = React.useMemo<SidebarContextProps>(
    () => ({
      state,
      open,
      setOpen,
      isMobile,
      openMobile,
      setOpenMobile,
      toggleSidebar,
    }),
    [state, open, setOpen, isMobile, openMobile, setOpenMobile, toggleSidebar],
  );

  const [stored, setStored] = useStoredSizes(RAIL_WIDTH_KEY);
  const width = clampRailWidth(stored.rail);
  const [resizing, setResizing] = React.useState(false);
  const railWidth: RailWidth = {
    width,
    resize: (px, persist) => setStored({ rail: clampRailWidth(px) }, persist),
    setResizing,
  };

  return (
    <SidebarContext.Provider value={contextValue}>
      <RailWidthContext.Provider value={railWidth}>
        <div
          data-slot="sidebar-wrapper"
          data-rail-resizing={resizing ? "" : undefined}
          style={{
            "--sidebar-width": `${width}px`,
            "--sidebar-width-icon": SIDEBAR_WIDTH_ICON,
            ...style,
          }}
          className={cn(
            "group/sidebar-wrapper relative flex min-h-svh w-full has-data-[variant=inset]:bg-sidebar",
            className,
          )}
          {...props}
        >
          {children}
        </div>
      </RailWidthContext.Provider>
    </SidebarContext.Provider>
  );
}

function Sidebar({
  side = "left",
  variant = "sidebar",
  collapsible = "offcanvas",
  className,
  children,
  dir,
  ...props
}: React.ComponentProps<"div"> & {
  side?: "left" | "right";
  variant?: "sidebar" | "floating" | "inset";
  collapsible?: "offcanvas" | "icon" | "none";
}) {
  const { isMobile, state, openMobile, setOpenMobile } = useSidebar();

  if (collapsible === "none") {
    return (
      <div
        data-slot="sidebar"
        className={cn(
          "flex h-full w-(--sidebar-width) flex-col bg-sidebar text-sidebar-foreground",
          className,
        )}
        {...props}
      >
        {children}
      </div>
    );
  }

  if (isMobile) {
    return (
      <Sheet open={openMobile} onOpenChange={setOpenMobile} {...props}>
        <SheetContent
          dir={dir}
          data-sidebar="sidebar"
          data-slot="sidebar"
          data-mobile="true"
          className="w-(--sidebar-width) bg-sidebar p-0 pt-[env(safe-area-inset-top)] pb-[env(safe-area-inset-bottom)] text-sidebar-foreground [&>button]:hidden"
          style={{
            "--sidebar-width": SIDEBAR_WIDTH_MOBILE,
          }}
          side={side}
        >
          <SheetHeader className="sr-only">
            <SheetTitle>{kitText("sidebar")}</SheetTitle>
            <SheetDescription>{kitText("sidebarDescription")}</SheetDescription>
          </SheetHeader>
          <div className="flex h-full w-full flex-col">{children}</div>
        </SheetContent>
      </Sheet>
    );
  }

  return (
    <div
      className="group peer hidden text-sidebar-foreground md:block"
      data-state={state}
      data-collapsible={state === "collapsed" ? collapsible : ""}
      data-variant={variant}
      data-side={side}
      data-slot="sidebar"
    >
      {/* This is what handles the sidebar gap on desktop */}
      <div
        data-slot="sidebar-gap"
        className={cn(
          "relative w-(--sidebar-width) bg-transparent transition-[width] duration-(--motion-slow) ease-move in-data-rail-resizing:transition-none",
          "group-data-[collapsible=offcanvas]:w-0",
          "group-data-[side=right]:rotate-180",
          variant === "floating" || variant === "inset"
            ? "group-data-[collapsible=icon]:w-[calc(var(--sidebar-width-icon)+(--spacing(4)))]"
            : "group-data-[collapsible=icon]:w-(--sidebar-width-icon)",
        )}
      />
      <div
        data-slot="sidebar-container"
        data-side={side}
        className={cn(
          "absolute inset-y-0 z-float hidden w-(--sidebar-width) transition-[left,right,width] duration-(--motion-slow) ease-move in-data-rail-resizing:transition-none data-[side=left]:left-0 data-[side=left]:group-data-[collapsible=offcanvas]:left-[calc(var(--sidebar-width)*-1)] data-[side=right]:right-0 data-[side=right]:group-data-[collapsible=offcanvas]:right-[calc(var(--sidebar-width)*-1)] md:flex",
          // Adjust the padding for floating and inset variants.
          variant === "floating" || variant === "inset"
            ? "p-2 group-data-[collapsible=icon]:w-[calc(var(--sidebar-width-icon)+(--spacing(4))+2px)]"
            : "group-data-[collapsible=icon]:w-(--sidebar-width-icon) group-data-[side=left]:border-r group-data-[side=right]:border-l",
          className,
        )}
        {...props}
      >
        <div
          data-sidebar="sidebar"
          data-slot="sidebar-inner"
          className="flex size-full flex-col bg-sidebar group-data-[variant=floating]:rounded-lg group-data-[variant=floating]:shadow-sm group-data-[variant=floating]:ring-1 group-data-[variant=floating]:ring-sidebar-border"
        >
          {children}
        </div>
      </div>
    </div>
  );
}

function SidebarTrigger({ className, onClick, ...props }: React.ComponentProps<typeof Button>) {
  const { toggleSidebar } = useSidebar();

  return (
    <Button
      data-sidebar="trigger"
      data-slot="sidebar-trigger"
      variant="ghost"
      size="icon-sm"
      className={cn(className)}
      onClick={(event) => {
        onClick?.(event);
        toggleSidebar();
      }}
      {...props}
    >
      <PanelLeftIcon />
      <span className="sr-only">{kitText("toggleSidebar")}</span>
    </Button>
  );
}

/** How far the pointer moves before a press on the rail's edge is a drag, not a click. */
const RAIL_DRAG_START_PX = 3;
/** An arrow key's step on the rail's edge, in pixels. */
const RAIL_STEP_PX = 16;

const RAIL_EDGE =
  "absolute inset-y-0 z-chrome hidden w-4 transition-all ease-linear group-data-[side=left]:-right-4 group-data-[side=right]:left-0 after:absolute after:inset-y-0 after:start-1/2 after:w-[2px] hover:after:bg-sidebar-border sm:flex ltr:-translate-x-1/2 rtl:-translate-x-1/2";

/**
 * The rail's edge. Folded, a click unfolds it. Unfolded on a desktop it is a `separator` (`SidebarRailHandle`).
 */
function SidebarRail({ className }: { className?: string }) {
  const { toggleSidebar, state, isMobile } = useSidebar();
  const rail = React.useContext(RailWidthContext);
  if (state === "collapsed" || isMobile || rail === null) {
    return (
      <button
        data-sidebar="rail"
        data-slot="sidebar-rail"
        aria-label={kitText("toggleSidebar")}
        tabIndex={-1}
        onClick={toggleSidebar}
        title={kitText("toggleSidebar")}
        type="button"
        className={cn(
          RAIL_EDGE,
          "in-data-[side=left]:cursor-w-resize in-data-[side=right]:cursor-e-resize",
          "[[data-side=left][data-state=collapsed]_&]:cursor-e-resize [[data-side=right][data-state=collapsed]_&]:cursor-w-resize",
          "group-data-[collapsible=offcanvas]:translate-x-0 group-data-[collapsible=offcanvas]:after:left-full hover:group-data-[collapsible=offcanvas]:bg-sidebar",
          "[[data-side=left][data-collapsible=offcanvas]_&]:-right-2",
          "[[data-side=right][data-collapsible=offcanvas]_&]:-left-2",
          className,
        )}
      />
    );
  }

  return <SidebarRailHandle className={className} rail={rail} toggleSidebar={toggleSidebar} />;
}

/**
 * The unfolded rail's edge: dragged, or arrowed while focused, it sets the rail's width (kept across reloads once the
 * pointer lets go); a click without a drag folds it.
 */
function SidebarRailHandle({
  className,
  rail,
  toggleSidebar,
}: {
  className?: string | undefined;
  rail: RailWidth;
  toggleSidebar: () => void;
}) {
  /** The press in progress: where it started, the width then, the width drawn last, and whether it became a drag. */
  const press = React.useRef<{
    x: number;
    from: number;
    to: number;
    sign: number;
    dragged: boolean;
  } | null>(null);
  /** Set when a drag ends, so the click that follows it does not fold the rail. */
  const swallowClick = React.useRef(false);
  const onKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    const wanted: Record<string, number> = {
      ArrowLeft: rail.width - RAIL_STEP_PX,
      ArrowRight: rail.width + RAIL_STEP_PX,
      End: RAIL_WIDTH_MAX_PX,
      Home: RAIL_WIDTH_MIN_PX,
    };
    const to = wanted[event.key];
    if (to !== undefined) {
      event.preventDefault();
      rail.resize(to, true);
    }
  };
  return (
    <div
      data-sidebar="rail"
      data-slot="sidebar-rail"
      aria-label={kitText("resizeSidebar")}
      aria-orientation="vertical"
      aria-valuemax={RAIL_WIDTH_MAX_PX}
      aria-valuemin={RAIL_WIDTH_MIN_PX}
      aria-valuenow={rail.width}
      aria-valuetext={kitText("pixels", { n: rail.width })}
      role="separator"
      tabIndex={0}
      title={kitText("dragToResize")}
      onClick={() => {
        if (swallowClick.current) {
          swallowClick.current = false;
          return;
        }
        toggleSidebar();
      }}
      onKeyDown={onKeyDown}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        swallowClick.current = false;
        const sign = event.currentTarget.closest("[data-side=right]") === null ? 1 : -1;
        press.current = {
          x: event.clientX,
          from: rail.width,
          to: rail.width,
          sign,
          dragged: false,
        };
      }}
      onPointerMove={(event) => {
        const current = press.current;
        if (current === null || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
        const dx = (event.clientX - current.x) * current.sign;
        if (!current.dragged && Math.abs(dx) < RAIL_DRAG_START_PX) return;
        if (!current.dragged) {
          current.dragged = true;
          rail.setResizing(true);
        }
        current.to = current.from + dx;
        rail.resize(current.to, false);
      }}
      onLostPointerCapture={() => {
        const current = press.current;
        press.current = null;
        if (current?.dragged === true) {
          swallowClick.current = true;
          rail.setResizing(false);
          rail.resize(current.to, true);
        }
      }}
      className={cn(
        RAIL_EDGE,
        "cursor-col-resize touch-none outline-none focus-visible:after:bg-ring",
        className,
      )}
    />
  );
}

function SidebarInset({ className, ...props }: React.ComponentProps<"main">) {
  return (
    <main
      data-slot="sidebar-inset"
      className={cn(
        "relative flex w-full flex-1 flex-col bg-background md:peer-data-[variant=inset]:m-2 md:peer-data-[variant=inset]:ml-0 md:peer-data-[variant=inset]:rounded-xl md:peer-data-[variant=inset]:shadow-sm md:peer-data-[variant=inset]:peer-data-[state=collapsed]:ml-2",
        className,
      )}
      {...props}
    />
  );
}

function SidebarInput({ className, ...props }: React.ComponentProps<typeof Input>) {
  return (
    <Input
      data-slot="sidebar-input"
      data-sidebar="input"
      className={cn("h-8 w-full bg-background shadow-none", className)}
      {...props}
    />
  );
}

function SidebarHeader({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="sidebar-header"
      data-sidebar="header"
      className={cn("flex flex-col gap-rail p-rail-inset", className)}
      {...props}
    />
  );
}

/** The rail's foot: it adds no top space of its own, so it sits one gap (the scroller's) under the last item. */
function SidebarFooter({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="sidebar-footer"
      data-sidebar="footer"
      className={cn("flex flex-col gap-rail px-rail-inset pb-rail-inset", className)}
      {...props}
    />
  );
}

function SidebarSeparator({ className, ...props }: React.ComponentProps<typeof Separator>) {
  return (
    <Separator
      data-slot="sidebar-separator"
      data-sidebar="separator"
      className={cn("mx-2 w-auto bg-sidebar-border", className)}
      {...props}
    />
  );
}

/**
 * The rail's scroller, holding the groups. It carries the rhythm's one gap itself: a group adds none of its own, so the
 * last item of one group and the first of the next are as far apart as two items inside a group, and the same gap
 * pads its top and bottom: the first item sits one gap under the head, the last one gap over the rail's foot.
 */
function SidebarContent({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="sidebar-content"
      data-sidebar="content"
      className={cn(
        "no-scrollbar flex min-h-0 flex-1 flex-col gap-rail overflow-auto px-rail-inset py-rail group-data-[collapsible=icon]:overflow-hidden",
        className,
      )}
      {...props}
    />
  );
}

/** A run of items under one label (the home has none): the label band and the items are one gap apart, like any two items. */
function SidebarGroup({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="sidebar-group"
      data-sidebar="group"
      className={cn("relative flex w-full min-w-0 flex-col gap-rail", className)}
      {...props}
    />
  );
}

/**
 * A group's label: a separator band between runs of items, one rhythm high open (its word on the items' own inset) and
 * gone folded, so the icon rail is the items alone.
 */
function SidebarGroupLabel({
  className,
  render,
  ...props
}: useRender.ComponentProps<"div"> & React.ComponentProps<"div">) {
  return useRender({
    defaultTagName: "div",
    props: mergeProps<"div">(
      {
        className: cn(
          "rail-fade flex h-rail-label shrink-0 items-center overflow-hidden rounded-md px-2 text-2xs font-medium tracking-[0.07em] whitespace-nowrap text-subtle-foreground uppercase ring-sidebar-ring outline-hidden focus-visible:ring-2 [&>svg]:size-4 [&>svg]:shrink-0",
          className,
        ),
      },
      props,
    ),
    render,
    state: {
      slot: "sidebar-group-label",
      sidebar: "group-label",
    },
  });
}

function SidebarGroupAction({
  className,
  render,
  ...props
}: useRender.ComponentProps<"button"> & React.ComponentProps<"button">) {
  return useRender({
    defaultTagName: "button",
    props: mergeProps<"button">(
      {
        className: cn(
          "absolute top-3.5 right-3 flex aspect-square w-5 items-center justify-center rounded-md p-0 text-sidebar-foreground ring-sidebar-ring outline-hidden transition-transform group-data-[collapsible=icon]:hidden after:absolute after:-inset-2 hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2 md:after:hidden [&>svg]:size-4 [&>svg]:shrink-0",
          className,
        ),
      },
      props,
    ),
    render,
    state: {
      slot: "sidebar-group-action",
      sidebar: "group-action",
    },
  });
}

function SidebarGroupContent({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="sidebar-group-content"
      data-sidebar="group-content"
      className={cn("w-full text-sm", className)}
      {...props}
    />
  );
}

function SidebarMenu({ className, ...props }: React.ComponentProps<"ul">) {
  return (
    <ul
      data-slot="sidebar-menu"
      data-sidebar="menu"
      className={cn("flex w-full min-w-0 flex-col gap-rail", className)}
      {...props}
    />
  );
}

function SidebarMenuItem({ className, ...props }: React.ComponentProps<"li">) {
  return (
    <li
      data-slot="sidebar-menu-item"
      data-sidebar="menu-item"
      className={cn("group/menu-item relative flex flex-col gap-rail", className)}
      {...props}
    />
  );
}

/**
 * A rail item: `--rail-item-h` tall (32px, 44px on a touch screen) in both modes, so the expanded row and the folded
 * icon square are one shape. Folded, only its icon is laid out: its label and count leave the flow.
 */
const sidebarMenuButtonVariants = cva(
  "peer/menu-button group/menu-button flex w-full items-center gap-2 overflow-hidden rounded-md px-2 text-left text-sm ring-sidebar-ring outline-hidden transition-[width,height,padding] duration-(--motion-slow) ease-move group-has-data-[sidebar=menu-action]/menu-item:pr-8 group-data-[collapsible=icon]:size-rail-item group-data-[collapsible=icon]:justify-center group-data-[collapsible=icon]:p-0 hover:bg-muted hover:text-foreground focus-visible:ring-2 active:bg-sidebar-accent active:text-sidebar-accent-foreground disabled:pointer-events-none disabled:opacity-50 aria-disabled:pointer-events-none aria-disabled:opacity-50 data-open:hover:bg-sidebar-accent data-open:hover:text-sidebar-accent-foreground data-active:bg-sidebar-accent data-active:rounded-l-none data-active:shadow-[inset_2px_0_0_var(--primary)] data-active:font-medium data-active:text-sidebar-accent-foreground [&_svg]:size-4 [&_svg]:shrink-0 [&>:not(:first-child,.absolute)]:rail-fade [&>span:last-child]:truncate",
  {
    variants: {
      variant: {
        default:
          "hover:bg-muted hover:text-foreground data-active:hover:bg-sidebar-accent data-active:hover:text-sidebar-accent-foreground data-active:[&_svg]:stroke-2 data-active:data-child-current:bg-transparent data-active:data-child-current:hover:bg-muted group-data-[collapsible=icon]:data-active:data-child-current:bg-sidebar-accent",
        outline:
          "bg-background shadow-[0_0_0_1px_var(--sidebar-border)] hover:bg-sidebar-accent hover:text-sidebar-accent-foreground hover:shadow-[0_0_0_1px_var(--sidebar-accent)]",
      },
      // The height is each size's own: one `h-` utility per button, never two racing in the cascade.
      size: {
        default: "h-rail-item gap-3 text-sm font-medium",
        sm: "h-rail-item text-xs",
        /** A taller row that is never folded (the phone's sheet foot): folded, the icon square still wins. */
        lg: "h-12 text-sm",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  },
);

/**
 * A rail item. `childCurrent` is for the item an open child row sits under: open, the child holds the fill and this item
 * keeps only its accent words; folded the child is not drawn, so this item takes the fill back — one data attribute,
 * `data-child-current`, read by the item's classes rather than a per-item class chain.
 */
function SidebarMenuButton({
  render,
  isActive = false,
  childCurrent = false,
  variant = "default",
  size = "default",
  tooltip,
  className,
  ...props
}: useRender.ComponentProps<"button"> &
  React.ComponentProps<"button"> & {
    isActive?: boolean;
    childCurrent?: boolean;
    tooltip?: string | React.ComponentProps<typeof TooltipContent>;
  } & VariantProps<typeof sidebarMenuButtonVariants>) {
  const { isMobile, state } = useSidebar();
  const comp = useRender({
    defaultTagName: "button",
    props: mergeProps<"button">(
      {
        className: cn(sidebarMenuButtonVariants({ variant, size }), className),
      },
      props,
    ),
    render: tooltip ? <TooltipTrigger render={render} /> : render,
    state: {
      slot: "sidebar-menu-button",
      sidebar: "menu-button",
      size,
      active: isActive,
      childCurrent,
    },
    // Base UI would lowercase the key into `data-childcurrent`; the variants read `data-child-current`.
    stateAttributesMapping: {
      childCurrent: (value) => (value ? { "data-child-current": "" } : null),
    },
  });

  if (!tooltip) {
    return comp;
  }

  if (typeof tooltip === "string") {
    tooltip = {
      children: tooltip,
    };
  }

  return (
    <Tooltip>
      {comp}
      <TooltipContent
        side="right"
        align="center"
        hidden={state !== "collapsed" || isMobile}
        {...tooltip}
      />
    </Tooltip>
  );
}

function SidebarMenuAction({
  className,
  render,
  showOnHover = false,
  ...props
}: useRender.ComponentProps<"button"> &
  React.ComponentProps<"button"> & {
    showOnHover?: boolean;
  }) {
  return useRender({
    defaultTagName: "button",
    props: mergeProps<"button">(
      {
        className: cn(
          "absolute top-1.5 right-1 flex aspect-square w-5 items-center justify-center rounded-md p-0 text-sidebar-foreground ring-sidebar-ring outline-hidden transition-transform group-data-[collapsible=icon]:hidden peer-hover/menu-button:text-sidebar-accent-foreground peer-data-[size=default]/menu-button:top-1.5 peer-data-[size=lg]/menu-button:top-2.5 peer-data-[size=sm]/menu-button:top-1 after:absolute after:-inset-2 hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2 md:after:hidden [&>svg]:size-4 [&>svg]:shrink-0",
          showOnHover &&
            "group-focus-within/menu-item:opacity-100 group-hover/menu-item:opacity-100 peer-data-active/menu-button:text-sidebar-accent-foreground aria-expanded:opacity-100 md:opacity-0",
          className,
        ),
      },
      props,
    ),
    render,
    state: {
      slot: "sidebar-menu-action",
      sidebar: "menu-action",
    },
  });
}

function SidebarMenuBadge({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="sidebar-menu-badge"
      data-sidebar="menu-badge"
      className={cn(
        "pointer-events-none absolute top-1/2 right-2 flex h-4 min-w-5 -translate-y-1/2 items-center justify-center rounded-sm bg-muted px-1 font-mono text-[length:calc(0.625rem*var(--type-scale))] font-medium text-subtle-foreground tabular-nums data-[tone=danger]:bg-destructive-soft data-[tone=danger]:text-destructive peer-data-active/menu-button:bg-card select-none group-data-[collapsible=icon]:hidden peer-hover/menu-button:text-sidebar-accent-foreground peer-data-active/menu-button:text-sidebar-accent-foreground",
        className,
      )}
      {...props}
    />
  );
}

function SidebarMenuSkeleton({
  className,
  showIcon = false,
  ...props
}: React.ComponentProps<"div"> & {
  showIcon?: boolean;
}) {
  // Random width between 50 to 90%.
  const [width] = React.useState(() => `${Math.floor(Math.random() * 40) + 50}%`);

  return (
    <div
      data-slot="sidebar-menu-skeleton"
      data-sidebar="menu-skeleton"
      className={cn("flex h-8 items-center gap-2 rounded-md px-2", className)}
      {...props}
    >
      {showIcon && <Skeleton className="size-4 rounded-md" data-sidebar="menu-skeleton-icon" />}
      <Skeleton
        className="h-4 max-w-(--skeleton-width) flex-1"
        data-sidebar="menu-skeleton-text"
        style={{
          "--skeleton-width": width,
        }}
      />
    </div>
  );
}

function SidebarMenuSub({ className, ...props }: React.ComponentProps<"ul">) {
  return (
    <ul
      data-slot="sidebar-menu-sub"
      data-sidebar="menu-sub"
      className={cn(
        "mx-3.5 flex min-w-0 translate-x-px flex-col gap-rail border-l border-sidebar-border px-2.5 group-data-[collapsible=icon]:hidden",
        className,
      )}
      {...props}
    />
  );
}

function SidebarMenuSubItem({ className, ...props }: React.ComponentProps<"li">) {
  return (
    <li
      data-slot="sidebar-menu-sub-item"
      data-sidebar="menu-sub-item"
      className={cn("group/menu-sub-item relative", className)}
      {...props}
    />
  );
}

function SidebarMenuSubButton({
  render,
  size = "md",
  isActive = false,
  className,
  ...props
}: useRender.ComponentProps<"a"> &
  React.ComponentProps<"a"> & {
    size?: "sm" | "md";
    isActive?: boolean;
  }) {
  return useRender({
    defaultTagName: "a",
    props: mergeProps<"a">(
      {
        className: cn(
          "flex h-rail-item min-w-0 -translate-x-px items-center gap-2 overflow-hidden rounded-md px-2 text-sidebar-foreground ring-sidebar-ring outline-hidden group-data-[collapsible=icon]:hidden hover:bg-muted hover:text-foreground focus-visible:ring-2 active:bg-sidebar-accent active:text-sidebar-accent-foreground disabled:pointer-events-none disabled:opacity-50 aria-disabled:pointer-events-none aria-disabled:opacity-50 data-[size=md]:text-sm data-[size=sm]:text-xs data-active:bg-sidebar-accent data-active:rounded-l-none data-active:shadow-[inset_2px_0_0_var(--primary)] data-active:font-medium data-active:text-sidebar-accent-foreground [&>span:last-child]:truncate [&>svg]:size-4 [&>svg]:shrink-0",
          className,
        ),
      },
      props,
    ),
    render,
    state: {
      slot: "sidebar-menu-sub-button",
      sidebar: "menu-sub-button",
      size,
      active: isActive,
    },
  });
}

export {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupAction,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarInput,
  SidebarInset,
  SidebarMenu,
  SidebarMenuAction,
  SidebarMenuBadge,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSkeleton,
  SidebarMenuSub,
  SidebarMenuSubButton,
  SidebarMenuSubItem,
  SidebarProvider,
  SidebarRail,
  SidebarSeparator,
  SidebarTrigger,
  useSidebar,
};
