import type { Meta, StoryObj } from "@storybook/react-vite";
import { cn } from "cn";
import {
  CheckCheckIcon,
  ChevronDownIcon,
  Columns3Icon,
  LayersIcon,
  ListTreeIcon,
  PlusIcon,
  SearchIcon,
  XIcon,
} from "lucide-react";
import { expect } from "storybook/test";
import { PageHeader } from "@/components/page/PageHeader";
import { Button, buttonVariants } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { SidebarProvider } from "@/components/ui/sidebar";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Toggle } from "@/components/ui/toggle";
import { COMPACT_ICON } from "@/features/table/DataTable";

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
          size="icon-header"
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
        <Button className={icon} size="header" variant="ghost">
          <PlusIcon className="@max-3xl/toolbar:hidden" />
          <span className="@max-3xl/toolbar:sr-only">Filter</span>
        </Button>
        <Button className={icon} size="header" variant="outline">
          <CheckCheckIcon className="@3xl/toolbar:hidden" />
          <span className="@max-3xl/toolbar:sr-only">Mark 28 seen</span>
        </Button>
        <Button className={icon} size="header" variant="secondary">
          <LayersIcon />
          <span className="@max-3xl/toolbar:sr-only">Group: State</span>
          <ChevronDownIcon className="@max-3xl/toolbar:hidden" data-icon="inline-end" />
        </Button>
        <Button className={icon} size="header">
          <PlusIcon className="@3xl/toolbar:hidden" />
          <span className="@max-3xl/toolbar:sr-only">New todo…</span>
        </Button>
        <a
          className={cn(buttonVariants({ size: "header", variant: "outline" }), icon)}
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
        <Tabs className="@max-3xl/toolbar:hidden" defaultValue="keep">
          <TabsList size="header">
            <TabsTrigger value="keep">Keep in mind</TabsTrigger>
            <TabsTrigger value="docs">Documents</TabsTrigger>
          </TabsList>
        </Tabs>
        <Button aria-label="Columns" className={icon} size="icon-header" variant="outline">
          <Columns3Icon />
        </Button>
        <Button aria-label="Close" size="icon-header" variant="ghost">
          <XIcon />
        </Button>
      </div>
    </div>
  );
}

const meta = {
  component: AllControls,
  parameters: { layout: "fullscreen" },
  // The page header sticks under the scroller's padding: the frame gives it that padding.
  decorators: [
    (Story) => (
      <SidebarProvider className="min-h-0 p-4">
        <Story />
      </SidebarProvider>
    ),
  ],
  render: (args) => <PageHeader title="Inbox" toolbar={<AllControls {...args} />} />,
  title: "Features/Shell/HeaderControls",
} satisfies Meta<typeof AllControls>;

export default meta;
type Story = StoryObj<typeof meta>;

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

/** A wide header: every control drawn in full, each 32px tall (44px on a touch screen). */
export const Full: Story = {
  args: { compact: false },
  play: async ({ canvas }) => expectOneHeight(canvas, false),
};

/** A narrow header: the toolbar folds to icons, each a square at the same height. */
export const Compact: Story = {
  args: { compact: true },
  decorators: [
    (Story) => (
      <div className="w-[26rem]">
        <Story />
      </div>
    ),
  ],
  play: async ({ canvas }) => expectOneHeight(canvas, true),
};
