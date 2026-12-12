import json, subprocess, sys, time, os
cwd, *prompts = sys.argv[1:]
p = subprocess.Popen(["omp","--mode","rpc","--no-lsp","--no-skills","--no-extensions","--no-rules","--no-context-files","--no-title","--model","fake/fake-1"], cwd=cwd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
for i, m in enumerate(prompts):
    p.stdin.write(json.dumps({"id": f"p{i}", "type": "prompt", "message": m}) + "\n"); p.stdin.flush()
    t = time.time()
    while time.time() - t < 60:
        line = p.stdout.readline()
        if not line: break
        try: d = json.loads(line)
        except Exception: continue
        if d.get("type") == "prompt_result" and d.get("id") == f"p{i}": break
time.sleep(float(os.environ.get("SETTLE", "2")))
p.stdin.close(); p.wait(timeout=30)
