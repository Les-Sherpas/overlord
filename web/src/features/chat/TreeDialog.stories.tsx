import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { NOW } from "../../../.storybook/app";
import { TreeDialog } from "./TreeDialog";

const PATH = "/api/sessions/Ada/tree";

/** A message node; its role from its id: `u…` a user's, `a…` the assistant's. */
function turn(id: string, parentId: string | null, minute: number, text: string) {
  const role = id.startsWith("u") ? "user" : "assistant";
  return { id, message: { content: text, role, timestamp: NOW + minute * 60_000 }, parentId };
}

/** A session rewound once: the first plan's branch left behind, the second carried on to the latest answer. */
const TREE = {
  leafId: "a5",
  nodes: [
    turn("u1", null, 0, "The CI job for the web app is red since this morning, look at it"),
    turn("a1", "u1", 1, "The lint step fails: biome flags two unused imports in Composer.tsx."),
    turn("u2", "a1", 2, "Remove them and push"),
    turn("a2", "u2", 3, "Removed both imports and pushed 4f2c1e0 to feat/composer."),
    turn("u3", "a2", 4, "Also bump biome to the latest version while you are at it"),
    turn("a3", "u3", 5, "Bumped biome to 2.7.0: 41 new findings across web/src."),
    turn("u4", "a2", 6, "Run the whole web gate before you push anything else"),
    turn("a4", "u4", 7, "just web-gate passes: lint, typecheck and 1,204 tests."),
    turn("u5", "a4", 8, "Good. Open the pull request"),
    turn("a5", "u5", 9, "Opened #821 from feat/composer, its checks are running."),
  ],
};

/** The dialog `/tree` opens, over a session with one fork: the abandoned branch reads as another branch. */
const meta = {
  args: {
    onEditorText: fn(),
    onRewound: fn(),
    onOpenChange: fn(),
    open: true,
    project: "/test/workspace",
    session: "Ada",
  },
  component: TreeDialog,
  parameters: {
    api: {
      [`GET ${PATH}`]: TREE,
      [`POST ${PATH}/navigate`]: { cancelled: false },
    },
    // The modal draws over the page in a portal: each story in its own frame.
    docs: { story: { height: "40rem", inline: false } },
    layout: "fullscreen",
  },
  title: "Organisms/Chat/TreeDialog",
} satisfies Meta<typeof TreeDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Forked: Story = {};
