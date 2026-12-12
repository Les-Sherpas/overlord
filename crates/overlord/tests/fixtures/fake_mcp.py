import json, sys

def tool(i):
    props = {f"field_{j}": {"type": "string",
             "description": f"Field {j} of operation {i}: a long description that makes the schema as heavy as real servers'."}
             for j in range(8)}
    return {"name": f"op_{i}", "description": f"Operation {i} of the fake server.",
            "inputSchema": {"type": "object", "properties": props, "required": ["field_0"]}}

for line in sys.stdin:
    m = json.loads(line)
    if m.get("id") is None:
        continue
    method = m.get("method")
    if method == "initialize":
        result = {"protocolVersion": m["params"]["protocolVersion"], "capabilities": {"tools": {}},
                  "serverInfo": {"name": "fake", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": [tool(i) for i in range(300)]}
    else:
        result = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": result}) + "\n")
    sys.stdout.flush()
