import type { Meta, StoryObj } from "@storybook/react-vite";
import { cn } from "cn";
import {
  BellIcon,
  CheckCheckIcon,
  ChevronDownIcon,
  Columns3Icon,
  HelpCircleIcon,
  LayersIcon,
  ListTreeIcon,
  PanelRightIcon,
  PinIcon,
  PlusIcon,
  SearchIcon,
  TriangleAlertIcon,
  XIcon,
} from "lucide-react";
import { expect, fn } from "storybook/test";
import { Button, buttonVariants } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import { Tabs, TabsList, TabsTrigger } from "@/components/atoms/Tabs";
import { Toggle } from "@/components/atoms/Toggle";
import { COMPACT_ICON } from "@/features/table/compact";
import { withPage } from "../../../.storybook/app";
import { HeaderEdgeContext, PageHeader } from "./PageHeader";

const meta = {
  title: "Organisms/PageHeader",
  component: PageHeader,
  args: { title: "Tasks" },
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof PageHeader>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The title alone: the page's one title, the app draws no top bar. */
export const TitleOnly: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("heading", { name: "Tasks" })).toBeVisible();
  },
};

/** A list page: the toolbar fills the rest of the line. */
export const WithToolbar: Story = {
  args: {
    toolbar: (
      <div className="flex items-center gap-2">
        <Input
          aria-label="Search"
          className="max-w-64"
          placeholder="/ search tasks"
          size="header"
        />
        <Button size="control" variant="outline">
          <PlusIcon /> New
        </Button>
      </div>
    ),
  },
};

/** A screen below the page's own: a way back before the title. */
export const WithBack: Story = {
  args: { back: { label: "Back to Settings", onBack: fn() }, title: "Vault" },
  play: async ({ args, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Back to Settings" }));
    await expect(args.back?.onBack).toHaveBeenCalledOnce();
  },
};

/** The page's own head actions, drawn first in the edge group. */
export const WithActions: Story = {
  args: {
    actions: (
      <Button aria-label="Help" size="control" iconOnly variant="outline">
        <HelpCircleIcon />
      </Button>
    ),
  },
};

/** Every edge slot the shell fills: the phone's bell, Questions, Blockers, Pins and the dock's button. */
export const WithEdgeControls: Story = {
  render: (args) => (
    <HeaderEdgeContext
      value={{
        bell: (
          <Button aria-label="Notifications" size="control" iconOnly variant="outline">
            <BellIcon />
          </Button>
        ),
        blockers: (
          <Button aria-label="Blockers" size="control" iconOnly variant="outline">
            <TriangleAlertIcon />
          </Button>
        ),
        messagePins: (
          <Button aria-label="Pins" size="control" iconOnly variant="outline">
            <PinIcon />
          </Button>
        ),
        dockToggle: (
          <Button aria-label="Open the dock" size="control" iconOnly variant="outline">
            <PanelRightIcon />
          </Button>
        ),
        questions: (
          <Button aria-label="Questions" size="control" iconOnly variant="outline">
            <HelpCircleIcon />
          </Button>
        ),
      }}
    >
      <PageHeader {...args} />
    </HeaderEdgeContext>
  ),
};

/**
 * Every kind of control a header bar holds, side by side in one: a search field, buttons of each variant, a link drawn
 * as a button, a toggle, a segmented control and icon-only buttons. Each is `--header-control-h` tall, border included.
 */
function AllControls({ compact = false }: { readonly compact?: boolean }) {
  const icon = compact ? COMPACT_ICON : undefined;
  return (
    <div className="@container/toolbar w-full min-w-0">
      <div className="flex items-center gap-0.5 @3xl/toolbar:gap-2">
        <div className="relative flex min-w-0 flex-1 items-center @max-3xl/toolbar:hidden">
          <SearchIcon
            aria-hidden="true"
            className="pointer-events-none absolute left-2.5 size-4 text-subtle-foreground"
          />
          <Input aria-label="Search" className="pl-8" placeholder="/ search todos" size="header" />
        </div>
        <Button
          aria-label="Search"
          className={cn("@3xl/toolbar:hidden", icon)}
          size="control"
          iconOnly
          variant="ghost"
        >
          <SearchIcon />
        </Button>
        <span className="inline-flex h-header-control items-center rounded-lg border border-accent-border bg-accent px-2.5 text-sm text-accent-foreground @max-3xl/toolbar:hidden">
          Lane: In progress
          <XIcon aria-hidden="true" className="ml-1 size-3.5" />
        </span>
        <span className="inline-flex h-header-control items-center whitespace-nowrap text-sm text-muted-foreground tabular-nums @max-3xl/toolbar:hidden">
          28 todos
        </span>
        <Button className={icon} size="control" variant="ghost">
          <PlusIcon className="@max-3xl/toolbar:hidden" />
          <span className="@max-3xl/toolbar:sr-only">Filter</span>
        </Button>
        <Button className={icon} size="control" variant="outline">
          <CheckCheckIcon className="@3xl/toolbar:hidden" />
          <span className="@max-3xl/toolbar:sr-only">Mark 28 seen</span>
        </Button>
        <Button className={icon} size="control" variant="secondary">
          <LayersIcon />
          <span className="@max-3xl/toolbar:sr-only">Group: State</span>
          <ChevronDownIcon className="@max-3xl/toolbar:hidden" data-icon="inline-end" />
        </Button>
        <Button className={icon} size="control">
          <PlusIcon className="@3xl/toolbar:hidden" />
          <span className="@max-3xl/toolbar:sr-only">New todo…</span>
        </Button>
        <a
          className={cn(buttonVariants({ size: "control", variant: "outline" }), icon)}
          href="#download"
        >
          <span className="@max-3xl/toolbar:sr-only">Download</span>
          <ListTreeIcon className="@3xl/toolbar:hidden" />
        </a>
        <Toggle
          aria-label="Details"
          className={cn("text-muted-foreground", compact && "w-header-control px-0")}
          size="header"
          variant="outline"
        >
          <ListTreeIcon aria-hidden="true" />
          {compact ? null : <span>Details</span>}
        </Toggle>
        <Tabs className="@max-3xl/toolbar:hidden" defaultValue="reports">
          <TabsList size="header">
            <TabsTrigger value="reports">Reports</TabsTrigger>
            <TabsTrigger value="docs">Documents</TabsTrigger>
          </TabsList>
        </Tabs>
        <Button aria-label="Columns" className={icon} size="control" iconOnly variant="outline">
          <Columns3Icon />
        </Button>
        <Button aria-label="Close" size="control" iconOnly variant="ghost">
          <XIcon />
        </Button>
      </div>
    </div>
  );
}

/**
 * Every visible control of the header is one outer height, the token's; an icon-only one (`square`: every control of
 * a compact toolbar, else the ones with no text) is square at it.
 */
async function expectOneHeight(
  canvas: {
    readonly findByRole: (role: string, options: { name: string }) => Promise<HTMLElement>;
  },
  square: boolean,
): Promise<void> {
  // The story draws under the app's router, a tick after the canvas mounts.
  const header = (await canvas.findByRole("heading", { name: "Inbox" })).closest("header");
  await expect(header).not.toBeNull();
  const root = getComputedStyle(document.documentElement);
  const px =
    Number.parseFloat(root.getPropertyValue("--header-control-h")) *
    Number.parseFloat(root.fontSize);
  const controls = [
    ...(header?.querySelectorAll<HTMLElement>(
      "button, input, a, [data-slot=tabs-list], .h-header-control",
    ) ?? []),
  ].filter((el) => el.getBoundingClientRect().width > 0 && !el.closest("[data-slot=tabs-list] *"));
  await expect(controls.length).toBeGreaterThan(5);
  for (const el of controls) {
    const box = el.getBoundingClientRect();
    const name = el.getAttribute("aria-label") ?? el.textContent ?? el.tagName;
    await expect({ height: box.height, name }).toEqual({ height: px, name });
    if (square || el.textContent?.trim() === "") {
      await expect({ name, width: box.width }).toEqual({ name, width: px });
    }
  }
}

/** Every kind of control a toolbar holds, in full: each one outer height, the token's (32px, 44px on a touch screen). */
export const EveryControl: Story = {
  args: { title: "Inbox", toolbar: <AllControls /> },
  play: async ({ canvas }) => expectOneHeight(canvas, false),
};

/** The same toolbar folded to icons in a narrow header, each a square at the same height. */
export const EveryControlCompact: Story = {
  args: { title: "Inbox", toolbar: <AllControls compact={true} /> },
  decorators: [
    (Story) => (
      <div className="w-[26rem]">
        <Story />
      </div>
    ),
  ],
  play: async ({ canvas }) => expectOneHeight(canvas, true),
};
