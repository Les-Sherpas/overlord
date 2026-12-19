import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { GraphGroupBy, GraphLegend } from "./GraphChrome";

afterEach(cleanup);

describe("GraphGroupBy", () => {
  it("offers Repository and Shared files, and Project only once tickets carry one", () => {
    const first = render(<GraphGroupBy group="repo" hasProjects={false} onGroup={vi.fn()} />);
    expect(screen.queryByRole("button", { name: "Project" })).toBeNull();
    expect(screen.getByRole("button", { name: "Repository" })).toBeTruthy();
    first.unmount();
    render(<GraphGroupBy group="project" hasProjects onGroup={vi.fn()} />);
    expect(screen.getByRole("button", { name: "Project" })).toBeTruthy();
  });

  it("reports the group picked", () => {
    const onGroup = vi.fn();
    render(<GraphGroupBy group="repo" hasProjects={false} onGroup={onGroup} />);
    fireEvent.click(screen.getByRole("button", { name: "Shared files" }));
    expect(onGroup).toHaveBeenCalledWith("files");
  });
});

describe("GraphLegend", () => {
  it("hides the key behind a Legend button, and lists task edges only once opened", async () => {
    render(<GraphLegend vocab={{}} />);
    expect(screen.queryByText(/it holds up/u)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Legend" }));
    expect(await screen.findByText(/it holds up/u)).toBeTruthy();
    expect(screen.getByText("merges after")).toBeTruthy();
    expect(screen.queryByText("blocked by")).toBeNull();
  });
});
