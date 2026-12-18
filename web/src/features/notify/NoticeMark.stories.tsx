import type { NoticeKind } from "@overlord/core/notify/notify";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { KIND_TONE, NoticeMark } from "./NoticeMark";

const KINDS: readonly NoticeKind[] = ["success", "info", "warning", "error", "loading", "decision"];

const meta = {
  args: { kind: "error" },
  component: NoticeMark,
  title: "Molecules/Notify/NoticeMark",
} satisfies Meta<typeof NoticeMark>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One kind's mark. */
export const Failure: Story = {};

/** Every kind, each a distinct shape so it reads without its colour. */
export const EveryKind: Story = {
  render: () => (
    <ul className="flex flex-col gap-2 text-sm">
      {KINDS.map((kind) => (
        <li className={`flex items-center gap-2 ${KIND_TONE[kind]}`} key={kind}>
          <NoticeMark kind={kind} />
          {kind}
        </li>
      ))}
    </ul>
  ),
};

/** The dark theme. */
export const EveryKindDark: Story = { ...EveryKind, globals: { theme: "dark" } };
