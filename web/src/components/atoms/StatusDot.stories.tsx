import type { Meta, StoryObj } from "@storybook/react-vite";
import { StatusDot } from "@/components/atoms/StatusDot";

const TONES = [
  "ok",
  "destructive",
  "warn",
  "info",
  "primary",
  "muted",
  "neutral",
  "hollow",
  "half",
] as const;

const meta = {
  title: "Atoms/StatusDot",
  component: StatusDot,
  args: { tone: "ok" },
} satisfies Meta<typeof StatusDot>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One state mark; name it with `role="img"` and `aria-label` when nothing beside it says the state. */
export const Default: Story = {
  args: { "aria-label": "Online", role: "img", title: "Online" },
};

/** Every tone at both sizes: fills and rings tell states apart where colour alone could not. */
export const Tones: Story = {
  render: () => (
    <ul className="flex flex-col gap-2 text-xs text-muted-foreground">
      {TONES.map((tone) => (
        <li className="flex items-center gap-3" key={tone}>
          <StatusDot size="sm" tone={tone} />
          <StatusDot tone={tone} />
          <span className="font-mono">{tone}</span>
        </li>
      ))}
    </ul>
  ),
};

/** The legend swatch: a square, for a colour key beside a count. */
export const Square: Story = {
  render: () => (
    <ul className="flex flex-wrap items-center gap-4 text-xs text-muted-foreground">
      {(["ok", "warn", "destructive", "info", "neutral"] as const).map((tone) => (
        <li className="flex items-center gap-1.5" key={tone}>
          <StatusDot shape="square" tone={tone} />
          {tone}
        </li>
      ))}
    </ul>
  ),
};

/** A halo for a state that is active or calls for you, a rim so warn holds on a light row, a pulse for work in progress. */
export const Emphasis: Story = {
  render: () => (
    <div className="flex items-center gap-6 p-2">
      <StatusDot halo tone="info" />
      <StatusDot halo pulse tone="ok" />
      <StatusDot rim tone="warn" />
    </div>
  ),
};
