# Hindsight bench against a throwaway local container (never the live server):
#   docker run -d --name hs-study -p 18888:8888 -e HINDSIGHT_API_LLM_PROVIDER=ollama \
#     -e HINDSIGHT_API_LLM_BASE_URL=http://host.docker.internal:11434/v1 -e HINDSIGHT_API_LLM_MODEL=gemma3:4b \
#     -e HINDSIGHT_API_LLM_API_KEY=ollama -e HINDSIGHT_API_SKIP_LLM_VERIFICATION=true \
#     -e HINDSIGHT_API_RETAIN_MAX_COMPLETION_TOKENS=8000 ghcr.io/vectorize-io/hindsight:latest
# The bank study1 and its first document F01 were created by hand before this script ran.
import json, time, urllib.request, sys, statistics
B="http://localhost:18888/v1/default/banks/study1"
def call(path, body, method="POST", t=300):
    r=urllib.request.Request(B+path, data=json.dumps(body).encode(), method=method, headers={"content-type":"application/json"})
    return json.load(urllib.request.urlopen(r, timeout=t))
d=json.load(open("data/dataset.json"))
docs=[(f["id"],f["text"]) for f in d["facts"]]+[(f"D{i}",t) for i,t in enumerate(d["distractors"])]
rt=[]; tin=tout=0
for did,text in docs:
    if did=="F01": continue
    s=time.time(); r=call("/memories",{"items":[{"content":text,"document_id":did}]}); rt.append(time.time()-s)
    u=r.get("usage") or {}; tin+=u.get("input_tokens",0); tout+=u.get("output_tokens",0)
print("retain n",len(rt),"mean s",round(statistics.mean(rt),1),"in_tok",tin,"out_tok",tout, flush=True)
h1=h3=h8=0; mrr=0; kinds={}; lat=[]; miss=[]; counts=[]
for q in d["queries"]:
    s=time.time(); r=call("/memories/recall",{"query":q["q"],"budget":"mid","max_tokens":1024,"types":["world","experience"]}); lat.append(time.time()-s)
    ids=[]
    for x in r["results"]:
        if x["document_id"] not in ids: ids.append(x["document_id"])
    counts.append(len(r["results"]))
    p=ids.index(q["e"]) if q["e"] in ids else -1
    k=kinds.setdefault(q["kind"],[0,0,0,0]); k[0]+=1
    if p==0: h1+=1;k[1]+=1
    if 0<=p<3: h3+=1;k[2]+=1
    if p>=0: h8+=1;k[3]+=1;mrr+=1/(p+1)
    else: miss.append(q["e"]+":"+q["q"])
N=len(d["queries"]); lat.sort()
print(json.dumps({"hit1":round(h1/N,3),"hit3":round(h3/N,3),"hit8":round(h8/N,3),"mrr":round(mrr/N,3),"byKind":{k:{"hit1":round(v[1]/v[0],2),"hit3":round(v[2]/v[0],2),"hit8":round(v[3]/v[0],2)} for k,v in kinds.items()},"recall_s":{"p50":round(lat[N//2],2),"p95":round(lat[int(N*.95)],2),"max":round(lat[-1],2)},"avg_results":round(statistics.mean(counts),1),"misses":miss}))
