import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { SourceGlyph } from "./SourceGlyph";

const CHANNELS = ["slack", "gmail-work", "gmail-perso", "whatsapp", "imessage", "panel", "janitor"];

/** A picture standing in for one the user uploaded. */
const CUSTOM =
  "data:image/svg+xml," +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#446080"/>' +
      '<circle cx="32" cy="26" r="12" fill="#e3eaf3"/><rect x="14" y="42" width="36" height="14" rx="7" fill="#e3eaf3"/></svg>',
  );

const meta = {
  title: "Atoms/SourceGlyph",
  component: SourceGlyph,
  args: { channel: "slack", icon: null },
  parameters: { layout: "padded" },
} satisfies Meta<typeof SourceGlyph>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Every source at both sizes: the service's logo, the corner letter on the two Gmail mailboxes, and the generic marks. */
export const EverySource: Story = {
  render: () => (
    <div className="flex flex-col gap-4">
      {(["sm", "md"] as const).map((size) => (
        <div className="flex items-center gap-4" key={size}>
          {CHANNELS.map((c) => (
            <SourceGlyph channel={c} icon={null} key={c} size={size} />
          ))}
          <SourceGlyph channel="slack" icon={CUSTOM} size={size} />
        </div>
      ))}
    </div>
  ),
  play: async ({ canvas }) => {
    await expect(canvas.getAllByRole("img", { name: "Gmail (work)" })[0]).toHaveTextContent("W");
    await expect(canvas.getAllByRole("img", { name: "Gmail (personal)" })[0]).toHaveTextContent(
      "P",
    );
    await expect(canvas.getAllByRole("img", { name: "janitor" })).toHaveLength(2);
  },
};
