import type { AskJson } from "@overlord/api/client/types.gen";
import { Ctx, type PanelContext } from "@overlord/core/panel/context";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Asks } from "./Asks";

const ASK: AskJson = {
  call: null,
  created: "2027-01-15T08:00:10Z",
  html: "<form><p>Ship it?</p></form>",
  id: 1,
  session: "Ann",
  slug: null,
  urgent: null,
};

afterEach(cleanup);

describe("Asks", () => {
  it("names the task an asking session runs after it, in parentheses, and opens that ask in the Questions list from its button", async () => {
    const openAsk = vi.fn();
    const ctx: PanelContext = {
      act: () => undefined,
      openAsk,
      hrefOf: () => "#",
      open: () => undefined,
      project: "/test/workspace",
      prompt: () => undefined,
      vocab: {},
    };
    render(
      <Ctx value={ctx}>
        <Asks
          asks={[ASK]}
          shortcut={false}
          taskOf={(s) => (s === "Ann" ? "Fix the login redirect" : null)}
        />
      </Ctx>,
    );
    const band = screen.getByRole("region", { name: /Asks/u });
    const row = within(band).getByRole("listitem");
    expect(within(row).getByText("(Fix the login redirect)")).toBeTruthy();
    await userEvent.click(
      within(row).getByRole("button", { name: "Open Ann's ask (Fix the login redirect)" }),
    );
    expect(openAsk).toHaveBeenCalledWith(ASK);
  });
});
