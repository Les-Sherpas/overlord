// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import {
  type AskPart,
  answerLines,
  askSummary,
  type FormControl,
  formData,
  invalid,
  parseAsk,
} from "./parseForm";

/** The controls of a form, in document order, without the prose around them. */
function parseForm(html: string): FormControl[] {
  return parseAsk(html).filter((part) => part.kind !== "prose");
}

/** The `ask` tool's kind of form: a radio group, a checkbox group, a bounded number, a required text, a hidden. */
const FORM = `<form>
  <p>Session store</p>
  <label><input type="radio" name="store" value="sqlite" checked> SQLite: one file</label>
  <label><input type="radio" name="store" value="redis"> Redis: shared</label>
  <fieldset><legend>Features</legend>
    <label><input type="checkbox" name="features" value="auth"> Auth</label>
    <label><input type="checkbox" name="features" value="search" checked> Search</label>
  </fieldset>
  <label>Session lifetime (days) <input type="number" name="ttl" value="30" min="1" max="90"></label>
  <label>Note <input type="text" name="note" required></label>
  <input type="hidden" name="origin" value="panel">
  <input type="submit" name="go" value="Send">
</form>`;

/** The labels of a form's controls, a choice's options after a colon. */
function labels(controls: FormControl[]): string[] {
  return controls.map((c) =>
    c.kind === "choice" ? `${c.label}: ${c.choices.map((o) => o.label).join(" | ")}` : c.name,
  );
}

describe("parseForm", () => {
  it("reads each control, its label, its options and its defaults; a submit input is no field", () => {
    const controls = parseForm(FORM);
    expect(controls.map((c) => [c.kind, c.name])).toEqual([
      ["choice", "store"],
      ["choice", "features"],
      ["number", "ttl"],
      ["text", "note"],
      ["hidden", "origin"],
    ]);
    expect(labels(controls).slice(0, 2)).toEqual([
      "Session store: SQLite: one file | Redis: shared",
      "Features: Auth | Search",
    ]);
    expect(controls[2]).toMatchObject({
      label: "Session lifetime (days)",
      max: 90,
      min: 1,
      value: "30",
    });
    expect(controls[3]).toMatchObject({ label: "Note", required: true, value: "" });
  });

  it("decodes character references in values, labels and text, and sends the decoded value", () => {
    const controls = parseForm(`<form>
      <label>Team <select name="team"><option value="R&amp;D">Research &amp;
        development</option><option>Tom &amp; Jerry</option></select></label>
      <textarea name="t">
a &lt; b &#x2192; c</textarea>
    </form>`);
    expect(labels(controls)).toEqual(["Team: Research & development | Tom & Jerry", "t"]);
    expect(formData(controls)).toEqual({ t: "a < b → c", team: "R&D" });
    const team = controls[0];
    if (team?.kind !== "choice") {
      throw new Error("no select");
    }
    team.choices.forEach((o, i) => {
      o.checked = i === 1;
    });
    expect(formData(controls).team).toBe("Tom & Jerry");
  });

  it("never sends a disabled option: a disabled placeholder leaves a required select unanswered", () => {
    const controls = parseForm(`<form>
      <select name="size" required><option value="" disabled selected>Pick one</option>
        <option value="s">Small</option><option value="l">Large</option></select>
      <select name="plain"><option disabled>None yet</option><option value="x">X</option></select>
    </form>`);
    expect(formData(controls)).toEqual({ plain: "x" });
    expect(controls.map(invalid)).toEqual(["Choose one.", null]);
  });

  it("a multiple select and a checkbox group with a disabled box send arrays; a lone checkbox sends a string", () => {
    const controls = parseForm(`<form>
      <select name="langs" multiple><option selected>ts</option><option>rust</option><option selected>go</option></select>
      <input type="checkbox" name="opts" value="a" checked><input type="checkbox" name="opts" value="b" disabled checked>
      <label><input type="checkbox" name="ok" value="yes" required> I confirm</label>
    </form>`);
    expect(formData(controls)).toEqual({ langs: ["ts", "go"], opts: ["a"] });
    expect(controls.map(invalid)).toEqual([null, null, "Choose one."]);
    const ok = controls[2];
    if (ok?.kind !== "choice") {
      throw new Error("no checkbox");
    }
    for (const choice of ok.choices) {
      choice.checked = true;
    }
    expect(formData(controls).ok).toBe("yes");
  });

  it("a group's question survives a <p> around each button, and a <label for> names its control", () => {
    const controls = parseForm(`<form>
      <p>Which region?</p>
      <p><label><input type="radio" name="region" value="eu"> Europe</label></p>
      <p><label><input type="radio" name="region" value="us"> America</label></p>
      <label for="who">Your name</label><input id="who" name="who">
      <input id="later" name="later"><label for="later">Comes after</label>
    </form>`);
    expect(labels(controls)).toEqual(["Which region?: Europe | America", "who", "later"]);
    expect(controls.slice(1).map((c) => c.kind !== "hidden" && c.label)).toEqual([
      "Your name",
      "Comes after",
    ]);
  });

  it("checks the form's own constraints, and submits what the agent reads", () => {
    const controls = parseForm(FORM);
    expect(controls.map(invalid).filter((why) => why !== null)).toEqual(["Required."]);
    const ttl = controls[2];
    const note = controls[3];
    if (ttl?.kind !== "number" || note?.kind !== "text") {
      throw new Error("unexpected controls");
    }
    ttl.value = "0";
    expect(invalid(ttl)).toBe("From 1 to 90.");
    ttl.value = "91";
    expect(invalid(ttl)).toBe("From 1 to 90.");
    ttl.value = "45";
    note.value = "ship it";
    expect(formData(controls)).toEqual({
      features: ["search"],
      note: "ship it",
      origin: "panel",
      store: "sqlite",
      ttl: 45,
    });
  });

  it("decodes a pattern as the agent compiles it, and an empty pattern checks nothing", () => {
    const controls = parseForm(
      `<form><input name="a" pattern="[^&lt;&gt;]+"><input name="b" pattern=""></form>`,
    );
    const [a, b] = controls;
    if (a?.kind !== "text" || b?.kind !== "text") {
      throw new Error("unexpected controls");
    }
    a.value = "lt";
    expect(invalid(a)).toBeNull();
    a.value = "a<b";
    expect(invalid(a)).toBe("Doesn't match the format the question asks for.");
    b.value = "anything";
    expect(invalid(b)).toBeNull();
  });

  it("decodes numeric and named references in a label, a value and a hidden field", () => {
    const controls = parseForm(`<form>
      <label>Caf&eacute; &#233;t&#xE9; <input name="c" value="&quot;x&quot; &amp; y"></label>
      <input type="hidden" name="h" value="a&lt;b">
    </form>`);
    expect(controls[0]).toMatchObject({ label: "Café été", value: '"x" & y' });
    expect(formData(controls)).toEqual({ c: '"x" & y', h: "a<b" });
  });

  it("skips script, style and button content, and a select's single default is its first enabled option", () => {
    const controls = parseForm(`<form>
      <script>var x = "<input name='bad'>";</script>
      <button><input name="inside"></button>
      <label>Pick <select name="p"><option disabled>-</option><option>a</option><option>b</option></select></label>
    </form>`);
    expect(controls.map((c) => c.name)).toEqual(["p"]);
    expect(formData(controls)).toEqual({ p: "a" });
  });

  it("checks a required text field, minlength and maxlength, an email and a URL", () => {
    const controls = parseForm(`<form>
      <label>Code <input name="code" minlength="3" maxlength="4"></label>
      <label>Mail <input type="email" name="mail"></label>
      <label>Site <input type="url" name="site"></label>
    </form>`);
    const [code, mail, site] = controls;
    if (code?.kind !== "text" || mail?.kind !== "email" || site?.kind !== "url") {
      throw new Error("unexpected controls");
    }
    code.value = "ab";
    expect(invalid(code)).toBe("At least 3 characters.");
    code.value = "abcde";
    expect(invalid(code)).toBe("At most 4 characters.");
    mail.value = "nope";
    expect(invalid(mail)).toBe("Enter an email address, like name@example.com.");
    site.value = "not a url";
    expect(invalid(site)).toBe("Enter a full address, like https://example.com.");
  });
});

describe("parseAsk", () => {
  it("keeps the text no control is named by as prose, in order, and drops the text that names one", () => {
    const parts = parseAsk(`<form>
      <h3>Release 0.14 is ready to cut</h3>
      <p>Two migrations touch the sessions table.</p>
      <label>Channel <select name="channel"><option value="">Choose…</option><option>stable</option></select></label>
      <p>Which store?</p>
      <label><input type="radio" name="store" value="a"> A</label>
      <p>Thanks.</p>
    </form>`);
    expect(
      parts.map((p) =>
        p.kind === "prose" ? [p.text, p.heading] : [p.kind, "label" in p ? p.label : ""],
      ),
    ).toEqual([
      ["Release 0.14 is ready to cut", true],
      ["Two migrations touch the sessions table.", false],
      ["choice", "Channel"],
      ["choice", "Which store?"],
      ["Thanks.", false],
    ]);
  });

  it("treats a required select left on its empty placeholder as unanswered", () => {
    const [region] = parseForm(`<form><label>Region <select name="r" required>
      <option value="">Choose…</option><option value="eu">Europe</option></select></label></form>`);
    if (region?.kind !== "choice") {
      throw new Error("no select");
    }
    expect(region.source).toBe("select");
    expect(invalid(region)).toBe("Choose one.");
    region.choices.forEach((c, i) => {
      c.checked = i === 1;
    });
    expect(invalid(region)).toBeNull();
  });

  it("sums an ask up in one line: prose and questions, never option labels", () => {
    expect(
      askSummary(`<h3>Cut 0.14?</h3><p>Rollback is flagged.</p>
        <label><input type="radio" name="go" value="y"> Yes</label>
        <label><input type="radio" name="go" value="n"> No</label>`),
    ).toBe("Cut 0.14? · Rollback is flagged.");
  });

  it("sums an ask up to its first question, the rest left to the dialog", () => {
    expect(
      askSummary(`<p>Release is ready.</p><label>Channel <input type="text" name="c"></label>
        <label>Batch size <input type="number" name="b"></label>`),
    ).toBe("Release is ready. · Channel");
  });

  it("marks a single select the form left unmarked as preset, and one it marked as picked", () => {
    const [unmarked, marked] = parseForm(`<form>
      <select name="a"><option value="x">X</option><option value="y">Y</option></select>
      <select name="b"><option value="x">X</option><option value="y" selected>Y</option></select>
    </form>`);
    expect(unmarked).toMatchObject({ preset: true });
    expect(marked).not.toMatchObject({ preset: true });
  });
});

describe("the lead's own ask", () => {
  const DECK = `<form><h3>Merge these?</h3><booldeck>
    <card name="pr-1"><p>#1 <b>Split</b> roles</p><pre>+340 −120</pre><img src="/tmp/a.png" alt="diff"></card>
    <card name="pr-2"><p>#2 Notifications</p></card>
  </booldeck></form>`;

  it("reads a booldeck's cards as yes/no controls, each card's question and its detail as markdown", () => {
    const cards = parseAsk(DECK).filter((p) => p.kind === "card");
    expect(cards).toEqual([
      {
        detail: "```\n+340 −120\n```\n\n![diff](</tmp/a.png>)",
        kind: "card",
        label: "#1 **Split** roles",
        name: "pr-1",
        value: null,
      },
      { detail: "", kind: "card", label: "#2 Notifications", name: "pr-2", value: null },
    ]);
  });

  it("keeps a card's links, italics and line breaks as markdown", () => {
    const [card] = parseAsk(`<form><booldeck><card name="c">
      <p>See <a href="https://x.test/a b">the doc</a> <i>now</i><br>ok</p>
      <p>more <a href="https://x.test/p)q">here</a></p>
    </card></booldeck></form>`).filter((p) => p.kind === "card");
    expect(card).toMatchObject({
      detail: "more [here](<https://x.test/p)q>)",
      label: "See [the doc](<https://x.test/a b>) *now* ok",
    });
  });

  it("sends a card's yes or no as a boolean and leaves a skipped card out", () => {
    const parts = parseAsk(DECK).map((p) =>
      p.kind === "card" && p.name === "pr-1" ? { ...p, value: true } : p,
    );
    expect(formData(parts.filter((p): p is FormControl => p.kind !== "prose"))).toEqual({
      "pr-1": true,
    });
    expect(answerLines(parts)).toBe("- #1 **Split** roles: Yes");
  });

  it("keeps a table, a list and a code block whole as markdown prose", () => {
    const parts = parseAsk(
      '<form><table><tr><th>A</th><th>B</th></tr><tr><td>1 | 2</td><td><code>x</code></td></tr></table><ul><li>one</li><li>two</li></ul><input name="go"></form>',
    );
    expect(
      parts.filter((p) => p.kind === "prose").map((p) => (p.kind === "prose" ? p.markdown : null)),
    ).toEqual(["| A | B |\n| --- | --- |\n| 1 \\| 2 | `x` |", "- one\n- two"]);
  });

  it("offers Other on a group of two options or more: it replaces a radio's value and joins checkboxes", () => {
    const parts = parseAsk(FORM, { other: true });
    const store = parts.find((p) => p.kind === "choice" && p.name === "store");
    expect(store?.kind === "choice" ? store.other : null).toEqual({ checked: false, text: "" });
    expect(parseAsk(FORM).some((p) => p.kind === "choice" && p.other !== undefined)).toBe(false);
    const answered = parts.map((p): AskPart => {
      if (p.kind !== "choice") {
        return p.kind === "text" ? { ...p, value: "ok" } : p;
      }
      const choices =
        p.name === "store" ? p.choices.map((c) => ({ ...c, checked: false })) : p.choices;
      return {
        ...p,
        choices,
        other: { checked: true, text: p.name === "store" ? "Postgres" : "Audit" },
      };
    });
    const data = formData(answered.filter((p): p is FormControl => p.kind !== "prose"));
    expect(data).toMatchObject({ features: ["search", "Audit"], store: "Postgres" });
    expect(answerLines(answered)).toContain("- Session store: “Postgres”");
  });

  it("refuses an Other checked with no words", () => {
    const [store] = parseAsk(FORM, { other: true }).filter((p) => p.kind === "choice");
    expect(store && invalid({ ...store, other: { checked: true, text: " " } })).toBe(
      "Say what, or pick one of the options.",
    );
  });
});
