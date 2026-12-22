import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import type { TodosPage } from "../client/types.gen";
import { zTodos } from "../client/zod.gen";
import fixture from "../testing/fixtures/snapshot.json";
import { todosPage } from "../testing/todos";
import { todosKey } from "../todos";
import { todoPatcher } from "./todoCache";

const PROJECT = "/p";
const [source] = zTodos.parse(fixture.todos);
if (source === undefined) throw new Error("a todo fixture is required");
const FIRST = { ...source, id: "first", level: "NONE", state: "new" } as const;
const SECOND = { ...FIRST, id: "second" };
const PAGE = [...todosKey(PROJECT), "page", 1];
const OVERLAP = [...todosKey(PROJECT), "page", 2];
const UNRELATED = [...todosKey(PROJECT), "page", 3];

function setup() {
  const client = new QueryClient();
  client.setQueryData(PAGE, todosPage([FIRST, SECOND]));
  client.setQueryData(OVERLAP, todosPage([FIRST]));
  client.setQueryData(UNRELATED, todosPage([SECOND]));
  return { client, patch: todoPatcher(client, PROJECT) };
}

const page = (client: QueryClient, key = PAGE) => client.getQueryData<TodosPage>(key);

describe("optimistic todo edits", () => {
  it("takes back only the refused field of the refused row across the pages that hold it", () => {
    const { client, patch } = setup();
    const refuse = patch(FIRST.id, { level: "HIGH" });
    patch(SECOND.id, { level: "LOW" })(true);
    const accept = patch(FIRST.id, { state: "in_progress" });
    refuse(false);
    expect(page(client)?.items).toMatchObject([
      { id: FIRST.id, level: "NONE", state: "in_progress" },
      { id: SECOND.id, level: "LOW" },
    ]);
    expect(page(client, OVERLAP)?.items).toMatchObject([{ level: "NONE", state: "in_progress" }]);
    expect(page(client, UNRELATED)?.items).toMatchObject([{ level: "LOW" }]);
    accept(true);
  });

  it("does not undo a newer edit that returned to the same value", () => {
    const { client, patch } = setup();
    const refuse = patch(FIRST.id, { level: "HIGH" });
    const refuseMiddle = patch(FIRST.id, { level: "MEDIUM" });
    patch(FIRST.id, { level: "HIGH" })(true);
    refuse(false);
    refuseMiddle(false);
    expect(page(client)?.items[0]?.level).toBe("HIGH");
  });

  it("does not restore a refused predecessor if both edits fail", () => {
    const { client, patch } = setup();
    const refuseFirst = patch(FIRST.id, { level: "HIGH" });
    const refuseSecond = patch(FIRST.id, { level: "LOW" });
    refuseFirst(false);
    refuseSecond(false);
    expect(page(client)?.items[0]?.level).toBe("NONE");
  });

  it("keeps a pending picker through a refetch and rolls its refusal back to the fresh field", async () => {
    const { client, patch } = setup();
    const refuse = patch(FIRST.id, { level: "HIGH" });
    const fresh = { ...FIRST, level: "MEDIUM", note: "The server edited the note" } as const;
    const response = { ...todosPage([SECOND, fresh]), items: [SECOND, fresh] };
    await client.fetchQuery({ queryFn: () => response, queryKey: PAGE });
    expect(page(client)?.items).toMatchObject([{ id: SECOND.id }, { ...fresh, level: "HIGH" }]);
    refuse(false);
    expect(page(client)?.items).toMatchObject([{ id: SECOND.id }, fresh]);
    expect(page(client, OVERLAP)?.items).toMatchObject([FIRST]);
  });

  it("does not resurrect a removed cache entry or overwrite its replacement", () => {
    const { client, patch } = setup();
    const refuse = patch(FIRST.id, { level: "HIGH" });
    client.removeQueries({ queryKey: todosKey(PROJECT) });
    client.setQueryData(PAGE, todosPage([{ ...FIRST, level: "HIGH" }]));
    refuse(false);
    expect(page(client)?.items).toMatchObject([{ level: "HIGH" }]);
    expect(page(client, OVERLAP)).toBeUndefined();
  });
});
