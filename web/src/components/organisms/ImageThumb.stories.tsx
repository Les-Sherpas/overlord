import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { ImageStrip, ImageThumb } from "./ImageThumb";

/** A picture of `w`×`h` as an SVG data URI, in the theme's own colours. */
function picture(w: number, h: number): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><rect width="100%" height="100%" fill="gray"/><text x="5%" y="50%" font-size="${Math.round(Math.min(w, h) / 6)}" fill="white" font-family="sans-serif">${w}×${h}</text></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

const meta = {
  title: "Organisms/ImageThumb",
  component: ImageThumb,
  args: { name: "Image 1 of 1", src: picture(1200, 800) },
  parameters: { layout: "padded" },
} satisfies Meta<typeof ImageThumb>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One picture as a thumbnail; a click opens it in the viewer. */
export const Single: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("button", { name: "Open image 1 of 1 full size" })).toBeVisible();
  },
};

/** Several pictures as a wrapping row, the list named for a screen reader. */
export const Strip: Story = {
  render: () => (
    <ImageStrip
      images={[
        { name: "Image 1 of 3", src: picture(1200, 800) },
        { name: "Image 2 of 3", src: picture(600, 900) },
        { name: "Image 3 of 3", src: picture(900, 900) },
      ]}
      label="Attached images"
    />
  ),
  play: async ({ canvas }) => {
    await expect(canvas.getAllByRole("listitem")).toHaveLength(3);
  },
};
