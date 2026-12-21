import type { Meta, StoryObj } from "@storybook/react-vite";
import { ArrowRightIcon, PlusIcon } from "lucide-react";
import { expect, fn } from "storybook/test";
import {
  Button,
  type ButtonSize,
  type ButtonVariant,
  buttonVariants,
} from "@/components/atoms/Button";

const meta = {
  title: "Atoms/Button",
  component: Button,
  args: { children: "Save changes", onClick: fn() },
  argTypes: {
    size: { control: "select", options: ["inline", "dense", "control", "hero", "flush"] },
    variant: {
      control: "select",
      options: [
        "default",
        "outline",
        "secondary",
        "ghost",
        "destructive",
        "quiet",
        "subtle",
        "link",
        "row",
        "bare",
      ],
    },
  },
} satisfies Meta<typeof Button>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The one main action of a view; a click calls `onClick` once. */
export const Default: Story = {
  play: async ({ args, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Save changes" }));
    await expect(args.onClick).toHaveBeenCalledOnce();
  },
};

const BOXED: readonly ButtonVariant[] = [
  "default",
  "outline",
  "secondary",
  "ghost",
  "destructive",
  "quiet",
  "subtle",
  "link",
];
const SIZES: readonly { readonly size: ButtonSize; readonly role: string }[] = [
  { size: "inline", role: "24px, in a row or a line of facts" },
  { size: "dense", role: "28px, in a dock row, a card, the composer" },
  { size: "control", role: "32px, forms, toolbars, every header" },
  { size: "hero", role: "36px, a gate's call to action" },
  { size: "flush", role: "the text's own size, in a sentence" },
];

function Grid() {
  return (
    <div className="flex flex-col gap-6 bg-background p-6 text-foreground">
      {SIZES.map(({ size, role }) => (
        <section className="flex flex-col gap-2" key={size}>
          <h3 className="text-xs text-muted-foreground">
            <code>{size}</code>: {role}
          </h3>
          <div className="flex flex-wrap items-center gap-2">
            {BOXED.map((variant) => (
              <Button key={variant} size={size} variant={variant}>
                {variant}
              </Button>
            ))}
            {size === "flush" ? null : (
              <Button aria-label={`${size} icon`} iconOnly size={size} variant="outline">
                <PlusIcon />
              </Button>
            )}
          </div>
        </section>
      ))}
    </div>
  );
}

/** Every variant at every size, with the icon-only square at each: the whole vocabulary of the app. */
export const VariantsBySize: Story = { render: () => <Grid /> };

/** The same grid in the dark scheme, whatever the toolbar's theme. */
export const Dark: Story = {
  render: () => (
    <div className="dark">
      <Grid />
    </div>
  ),
};

/** A second action beside the main one, such as Cancel. */
export const Outline: Story = { args: { children: "Cancel", variant: "outline" } };

/** A quiet action in a dense row; bordered here, not transparent (DESIGN.md). */
export const Ghost: Story = { args: { children: "Show all", variant: "ghost" } };

/** An action that destroys data; pair it with a confirmation. */
export const Destructive: Story = { args: { children: "Delete", variant: "destructive" } };

/** An icon in a bar, no box until hovered: a tab's ×, a filter pill; `aria-pressed` fills it with the accent. */
export const Quiet: Story = {
  args: { "aria-pressed": true, children: "All", size: "inline", variant: "quiet" },
};

/** A text action inside muted text, underlined on hover. */
export const Subtle: Story = { args: { children: "Show all", size: "flush", variant: "subtle" } };

/** An action that reads as inline text. */
export const Link: Story = { args: { children: "View the log", size: "flush", variant: "link" } };

/** A whole row of a list: left-aligned, full width, the row lays out its own content. */
export const Row: Story = {
  render: (args) => (
    <div className="w-72">
      <Button {...args} className="gap-2 px-2 py-1.5" variant="row">
        <span className="font-medium">Revision 4</span>
        <span className="text-xs text-muted-foreground">by Ann</span>
      </Button>
    </div>
  ),
};

/** No look of its own: a focusable trigger whose look another component draws (a chip, a meter, a strip cell). */
export const Bare: Story = {
  args: {
    children: "A chip with a tooltip",
    className: "rounded-md bg-muted px-1.5",
    variant: "bare",
  },
};

/** Icon only: the accessible name comes from `aria-label`, or from `title`, which is also its tooltip. */
export const IconOnly: Story = {
  args: { "aria-label": "Add", children: <PlusIcon />, iconOnly: true, variant: "outline" },
};

/** An icon after the label: `data-icon="inline-end"` tightens the padding on that side. */
export const WithIcon: Story = {
  args: {
    children: (
      <>
        Continue
        <ArrowRightIcon data-icon="inline-end" />
      </>
    ),
  },
};

/** A link that must stay an `<a>` takes the same look from `buttonVariants`. */
export const AsLink: Story = {
  render: () => (
    <a className={buttonVariants({ variant: "outline" })} href="/">
      Open the page
    </a>
  ),
};

/** An action that cannot run yet: greyed, and the pointer passes over it. */
export const Disabled: Story = {
  args: { disabled: true },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("button", { name: "Save changes" })).toBeDisabled();
  },
};
