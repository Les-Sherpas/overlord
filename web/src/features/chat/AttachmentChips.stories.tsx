import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { withReading } from "../../../.storybook/frame";
import { FileChips, ImageChips } from "./AttachmentChips";

/** A small picture as a data URL: a screenshot's stand-in. */
const PREVIEW = `data:image/svg+xml,${encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" width="56" height="56"><rect width="56" height="56" fill="steelblue"/><circle cx="20" cy="22" r="8" fill="white"/></svg>',
)}`;

const meta = {
  args: {
    files: [
      { id: 1, name: "demo.mov", path: null, size: 48_000_000, type: "video/quicktime" },
      {
        id: 2,
        name: "guard.test.ts",
        path: "/tmp/up/guard.test.ts",
        size: 2_400,
        type: "text/plain",
      },
      {
        id: 3,
        name: "a-report-with-a-name-far-longer-than-the-chip-can-hold.pdf",
        path: "/tmp/up/report.pdf",
        size: 1_200_000,
        type: "application/pdf",
      },
    ],
    remove: fn(),
  },
  component: FileChips,
  decorators: [withReading("wide")],
  title: "Molecules/Chat/AttachmentChips",
} satisfies Meta<typeof FileChips>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Files the next prompt names: one still uploading, two ready, a long name cut. */
export const Files: Story = {};

/** The dark theme. */
export const FilesDark: Story = { globals: { theme: "dark" } };

/** Images the next prompt carries: one being prepared, one ready, one whose preparing failed (Retry). */
export const Images: Story = {
  render: () => (
    <ImageChips
      images={[
        { content: null, error: null, id: 1, preview: PREVIEW },
        {
          content: { data: "", mimeType: "image/png", type: "image" },
          error: null,
          id: 2,
          preview: PREVIEW,
        },
        { content: null, error: "The image could not be read", id: 3, preview: PREVIEW },
      ]}
      remove={fn()}
      retry={fn()}
    />
  ),
};
