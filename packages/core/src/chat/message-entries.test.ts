import { zMessage } from "@overlord/api/events";
import { describe, expect, it } from "vitest";
import cases from "../../../../crates/overlord/tests/fixtures/message-entries.json";
import { messageEntries } from "./fold";

// The rows overlordd maps a persisted message with (`api/transcript.rs`, `tests/it/api_events.rs`): a live message is
// drawn as the entries it will be read back as, so the two mappings give the same entries for the same message.
describe("the entries of an agent message, as overlordd draws them", () => {
  it.each(cases)("$name", ({ message, entries }) => {
    const drawn = messageEntries(zMessage.parse(message)).map(
      ({ at: _at, id: _id, ts: _ts, ...entry }) => entry,
    );
    expect(drawn).toEqual(entries);
  });
});
