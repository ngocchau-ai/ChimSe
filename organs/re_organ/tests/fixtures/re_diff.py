import json,subprocess,sys,os
C="/home/claude/craft-anything/target/release/craft-anything-cli"
R="/home/claude/craft-anything/target/release/re-organ"
VOL={"id","elapsed_ms","duration_ms","timestamp","created_at","generated_at","recorded_at","at","time","session"}
def norm(v):
  if isinstance(v,dict): return {k:norm(x) for k,x in v.items() if k not in VOL}
  if isinstance(v,list): return [norm(x) for x in v]
  return v
def run(cmd):
  try:
    p=subprocess.run(cmd,capture_output=True,timeout=120,env={**os.environ,"HOME":"/tmp/re_home"})
    out=p.stdout.decode(errors='replace').strip()
    try: return norm(json.loads(out))
    except Exception: return {"_raw":out[:300],"_err":p.stderr.decode(errors='replace')[:300]}
  except subprocess.TimeoutExpired: return {"_timeout":True}
tools=json.load(open('/tmp/re_r0_target.json'))
samples=sys.argv[1:]
ok=bad=0;errs_both=0;okcount=0;diffs=[]
for s in samples:
  for t in tools:
    a=run([C,"--deep",t.replace('_','-'),s,"--format","json"])
    b=run([R,"call",t,"--target",s])
    if a==b:
      ok+=1
      if isinstance(a,dict) and "error" in a: errs_both+=1
      else: okcount+=1
    else:
      bad+=1; diffs.append((s,t,json.dumps(a)[:240],json.dumps(b)[:240]))
print(json.dumps({"compared":ok+bad,"identical":ok,"identical_success":okcount,"identical_error":errs_both,"different":bad}))
for d in diffs[:12]: print("DIFF",d[0],d[1],"\n  cli:",d[2],"\n  org:",d[3])
