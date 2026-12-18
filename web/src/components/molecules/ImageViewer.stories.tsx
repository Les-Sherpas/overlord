import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor, within } from "storybook/test";
import { ViewableImage } from "./ImageViewer";

/** A picture of `w`×`h` as an SVG data URI: a gradient and its size written on it. */
function picture(w: number, h: number): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><defs><linearGradient id="g"><stop offset="0" stop-color="gray"/><stop offset="1" stop-color="silver"/></linearGradient></defs><rect width="100%" height="100%" fill="url(#g)"/><text x="5%" y="50%" font-size="${Math.round(Math.min(w, h) / 6)}" fill="white" font-family="sans-serif">${w}×${h}</text></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

const meta = {
  component: ViewableImage,
  title: "Molecules/ImageViewer",
} satisfies Meta<typeof ViewableImage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** What the trigger shows: the picture drawn inline, as the file panel does (the chat's thumbnails are `ImageThumb`). */
const inline = (src: string) => <img alt="" className="max-w-48 rounded-md" src={src} />;

/** Opens, fills the viewport, expands with its button and leaves full screen with Esc. */
export const Large: Story = {
  args: { children: inline(picture(2400, 1600)), name: "Image 1 of 1", src: picture(2400, 1600) },
  play: async ({ canvas, canvasElement, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Open image 1 of 1 full size" }));
    const body = within(canvasElement.ownerDocument.body);
    const dialog = await body.findByRole("dialog", { name: "Image 1 of 1" });
    await waitFor(() => expect(dialog).toBeVisible());
    await userEvent.click(within(dialog).getByRole("button", { name: "Expand to full screen" }));
    await expect(within(dialog).getByRole("button", { name: "Exit full screen" })).toBeVisible();
    await userEvent.keyboard("{Escape}");
    await expect(
      within(dialog).getByRole("button", { name: "Expand to full screen" }),
    ).toBeVisible();
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(body.queryByRole("dialog")).toBeNull());
  },
};

/** A small picture opens scaled up to the room there is. */
export const Small: Story = {
  args: { children: inline(picture(300, 200)), name: "Small screenshot", src: picture(300, 200) },
  play: async ({ canvas, canvasElement, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Open small screenshot full size" }));
    const body = within(canvasElement.ownerDocument.body);
    const img = await body.findByRole("img", { name: "Small screenshot" });
    await waitFor(() => expect(img.getBoundingClientRect().width).toBeGreaterThan(300));
  },
};

/** A tall picture fits by its height. */
export const Tall: Story = {
  args: { children: inline(picture(600, 2400)), name: "Long page", src: picture(600, 2400) },
};
