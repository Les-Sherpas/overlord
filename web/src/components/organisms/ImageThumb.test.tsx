import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ImageThumb } from "./ImageThumb";

describe("ImageThumb", () => {
  it("opens a thumbnail full size", async () => {
    render(<ImageThumb name="shot" src="/api/files/image?path=%2Ftmp%2Fshot.png" />);
    await userEvent.setup().click(screen.getByRole("button", { name: "Open shot full size" }));
    expect((await screen.findByRole("img", { name: "shot" })).getAttribute("src")).toBe(
      "/api/files/image?path=%2Ftmp%2Fshot.png",
    );
  });
});
