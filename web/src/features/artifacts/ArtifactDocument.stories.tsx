import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, within } from "storybook/test";
import { withArtifactFiles } from "../../../.storybook/artifactFiles";
import { withDock, withDockTab } from "../../../.storybook/dock";
import { ArtifactDocument } from "./ArtifactDocument";
import { ENTRIES } from "./fixtures";

/** The fixture artifact `id`, as the list reads it. */
function entry(id: string) {
  const found = ENTRIES.find((e) => e.id === id);
  if (found === undefined) {
    throw new Error(`no fixture artifact ${id}`);
  }
  return found;
}

const meta = {
  component: ArtifactDocument,
  decorators: [withDockTab, withArtifactFiles, withDock],
  parameters: { docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Organisms/Artifacts/ArtifactDocument",
} satisfies Meta<typeof ArtifactDocument>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A report merged from a pull request: Markdown with its table and code, the pull request linked in the row. */
export const Report: Story = {
  args: { entry: entry("art-r3p0rt01") },
  play: async ({ canvasElement }) => {
    const panel = within(canvasElement);
    await expect(await panel.findByRole("heading", { name: /What changed/u })).toBeInTheDocument();
    await expect(panel.getByRole("link", { name: /acme\/app#412/u })).toHaveAttribute(
      "href",
      "https://github.com/acme/app/pull/412",
    );
  },
};

/** A document a session published: Markdown, no pull request. */
export const Doc: Story = { args: { entry: entry("art-d0c00001") } };

/** A set of pictures in reading order, each numbered, a click opening it full size. */
export const Images: Story = {
  args: { entry: entry("art-1mages01") },
  play: async ({ canvasElement }) => {
    const panel = within(canvasElement);
    await expect(await panel.findAllByRole("listitem")).toHaveLength(3);
  },
};

/** A diagram: the SVG drawn as a picture, never run. */
export const Diagram: Story = {
  args: { entry: entry("art-d1agram1") },
  play: async ({ canvasElement }) => {
    await expect(
      await within(canvasElement).findByRole("img", { name: "How a session reaches the shell" }),
    ).toBeInTheDocument();
  },
};

/** The report in the dark theme. */
export const ReportDark: Story = { ...Report, globals: { theme: "dark" } };
