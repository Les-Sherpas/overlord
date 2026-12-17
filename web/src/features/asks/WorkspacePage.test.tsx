import type { AskJson } from "@overlord/api/client/types.gen";
import { usePanel } from "@overlord/core/panel/context";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { setQuestionsOpen, useQuestionsMenu } from "@/features/questions/questionsMenu";
import { WorkspacePage } from "./WorkspacePage";

afterEach(() => {
  cleanup();
  act(() => setQuestionsOpen(false));
});

const ANN: AskJson = {
  call: null,
  created: "2027-01-15T08:00:00Z",
  html: "<form><label>Note <input name=note></label></form>",
  id: 7,
  session: "Ann",
  slug: null,
  urgent: null,
};

function Pointer() {
  const { openAsk } = usePanel();
  const menu = useQuestionsMenu();
  return (
    <>
      <button onClick={() => openAsk(ANN)} type="button">
        Open Ann
      </button>
      <output>{menu.open ? `open at ${menu.ask}` : "closed"}</output>
    </>
  );
}

describe("a workspace page's openAsk", () => {
  it("opens the Questions list at the ask and draws no dialog of its own", async () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <WorkspacePage
          asks={queue}
          hrefOf={() => "#"}
          open={() => undefined}
          project="/p"
          vocab={{}}
        >
          <Pointer />
        </WorkspacePage>
      </QueryClientProvider>,
    );
    await userEvent.click(screen.getByRole("button", { name: "Open Ann" }));
    expect(screen.getByRole("status").textContent).toBe("open at 7");
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
