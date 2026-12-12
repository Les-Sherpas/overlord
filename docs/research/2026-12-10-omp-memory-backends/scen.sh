# Scoping scenario for omp's mnemopi backend. Prerequisites, all under /tmp/ompstudy:
#   fake-provider.ts running on 127.0.0.1:19001, and agent/models.yml declaring provider `fake` (api openai-completions,
#   baseUrl http://127.0.0.1:19001/v1, model fake-1);
#   env.sh: export HOME=/tmp/ompstudy/ohome PI_CODING_AGENT_DIR=/tmp/ompstudy/agent OMP_DAEMON_DIR=/tmp/ompstudy/daemon
#           PI_CONFIG_DIR=.omp-study
#   git repositories: (cd proj-a && git init && git commit --allow-empty -m init && git worktree add ../proj-a-wt1 -b wt1)
#                     (cd proj-b && git init && git commit --allow-empty -m init)
# The hindsight runs used rpc.py the same way (python3 rpc.py <cwd> "STORE: …" / "ASK: …") with
#   memory.backend: hindsight, hindsight.apiUrl: http://localhost:18888, bankId: study-omp, scoping: per-project-tagged.
. /tmp/ompstudy/env.sh
cd /tmp/ompstudy
run() { (cd "$1" && timeout 90 omp -p --no-lsp --no-skills --no-extensions --no-rules --no-context-files --no-title --model fake/fake-1 "$2" >/dev/null 2>&1); }
for sc in per-project per-project-tagged global; do
  rm -rf agent/memories agent/sessions
  cat > agent/config.yml <<C
memory:
  backend: mnemopi
mnemopi:
  noEmbeddings: true
  llmMode: none
  scoping: $sc
  retainEveryNTurns: 1
tools:
  commands: false
C
  : > fake/requests.jsonl
  run proj-a "STORE: The Quillfeather deploy gate is named Foghorn and requires two approvals."
  run proj-b "STORE: GLOBAL The shared lint preset is named Blorptide everywhere."
  for d in proj-a proj-a-wt1 proj-b; do run $d "ASK: what is the deploy gate named and which lint preset"; done
  echo "### $sc  banks: $(ls agent/memories/mnemopi/banks 2>/dev/null | tr '\n' ' ') shared: $(ls agent/memories/mnemopi 2>/dev/null | tr '\n' ' ')"
  python3 - <<'P'
import json,re
for l in open('/tmp/ompstudy/fake/requests.jsonl'):
    d=json.loads(l)
    cwd=re.search(r"ompstudy/([\w-]+)'",d['lastUser']); u=re.search(r'(STORE|ASK):[^"\\]{0,40}',d['lastUser'])
    print((cwd.group(1) if cwd else '?').ljust(12), d['lastRole'].ljust(5), (u.group(0) if u else '')[:45].ljust(46), 'INJECT:', 'Y' if d['sysFound'] else 'n', '| TOOL:', d['toolOut'][:150].replace('\\n',' '))
P
done
