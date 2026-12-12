import { appendFileSync } from "node:fs";
const LOG = "/tmp/ompstudy/fake/requests.jsonl";
const sse = (o: unknown) => `data: ${JSON.stringify(o)}\n\n`;
Bun.serve({
  port: 19001, hostname: "127.0.0.1", idleTimeout: 120,
  async fetch(req) {
    const url = new URL(req.url);
    if (url.pathname.endsWith("/models")) return Response.json({ data: [{ id: "fake-1", object: "model" }] });
    if (!url.pathname.endsWith("/chat/completions")) return new Response("nf", { status: 404 });
    const body: any = await req.json();
    const msgs: any[] = body.messages ?? [];
    const sys = msgs.filter(m => m.role === "system" || m.role === "developer").map(m => typeof m.content === "string" ? m.content : JSON.stringify(m.content)).join("\n");
    const last = msgs[msgs.length - 1];
    const text = (m: any) => typeof m?.content === "string" ? m.content : JSON.stringify(m?.content ?? "");
    const lastUser = [...msgs].reverse().find(m => m.role === "user");
    const tools = (body.tools ?? []).map((t: any) => t.function?.name);
    appendFileSync(LOG, JSON.stringify({ t: Date.now(), tools, sysHasMemories: /<memories>/.test(sys), memories: (sys.match(/<memories>[\s\S]*<\/memories>/) ?? [""])[0].slice(0, 3000), lastRole: last?.role, sysFound: (sys.match(/.{0,60}(Foghorn|Valkey-canary|Blorptide).{0,80}/) ?? [""])[0], bodyFound: (JSON.stringify(msgs).match(/.{0,120}(Foghorn|Blorptide).{0,60}/) ?? [""])[0], firstRoles: msgs.map((m: any) => m.role).join(","), toolOut: last?.role === "tool" ? text(last).slice(0, 600) : "", lastUser: text(lastUser).slice(0, 300), nmsgs: msgs.length }) + "\n");
    let delta: any;
    const u0 = text(lastUser); const um = u0.match(/(STORE|ASK):\s*([^"\\]*)/); const u = um ? um[1] + ": " + um[2] : u0;
    if (last?.role === "tool") delta = { content: "tool done: " + text(last).slice(0, 200) };
    else if (/^STORE:/.test(u) && tools.includes("retain")) {
      const fact = u.replace(/^STORE:\s*/, "");
      delta = { tool_calls: [{ index: 0, id: "call_1", type: "function", function: { name: "retain", arguments: JSON.stringify({ items: [{ content: fact, ...(/GLOBAL/.test(u) ? { scope: "global" } : {}) }] }) } }] };
    } else if (/^ASK:/.test(u) && tools.includes("recall")) {
      delta = { tool_calls: [{ index: 0, id: "call_2", type: "function", function: { name: "recall", arguments: JSON.stringify({ query: u.replace(/^ASK:\s*/, "") }) } }] };
    } else delta = { content: "ok" };
    const finish = delta.tool_calls ? "tool_calls" : "stop";
    const chunks = [sse({ id: "c1", object: "chat.completion.chunk", model: "fake-1", choices: [{ index: 0, delta: { role: "assistant", ...delta }, finish_reason: null }] }),
      sse({ id: "c1", object: "chat.completion.chunk", model: "fake-1", choices: [{ index: 0, delta: {}, finish_reason: finish }], usage: { prompt_tokens: 10, completion_tokens: 5, total_tokens: 15 } }), "data: [DONE]\n\n"];
    if (body.stream === false) return Response.json({ id: "c1", object: "chat.completion", model: "fake-1", choices: [{ index: 0, message: { role: "assistant", ...delta }, finish_reason: finish }], usage: { prompt_tokens: 10, completion_tokens: 5, total_tokens: 15 } });
    return new Response(chunks.join(""), { headers: { "content-type": "text/event-stream" } });
  },
});
console.log("fake up");
