import type { AskJson } from "@overlord/api/client/types.gen";
import { usePanel } from "@overlord/core/panel/context";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { getReaderRequest } from "@/features/dock/readerRequests";
import { WorkspacePage } from "./WorkspacePage";

afterEach(cleanup);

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
  return (
    <button onClick={() => openAsk(ANN)} type="button">
      Open Ann
    </button>
  );
}

describe("a workspace page's openAsk", () => {
  it("asks the dock's Questions tab to open at the ask and draws no dialog of its own", async () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <WorkspacePage
          asks={[ANN]}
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
    expect(getReaderRequest()).toMatchObject({ item: "ask:7", tab: "questions" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
