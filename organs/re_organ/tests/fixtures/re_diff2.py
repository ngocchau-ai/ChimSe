import json,subprocess,os,sys
sys.path.insert(0,'/tmp'); 
C="/home/claude/craft-anything/target/release/craft-anything-cli"; R="/home/claude/craft-anything/target/release/re-organ"
exec(open('/tmp/re_diff.py').read().split("tools=json.load")[0])
res=[];ok=bad=succ=0
for s in ["sample.exe"]:
  fl=run([R,"call","native_functions_list","--target",s,"--params",'{"limit":300}'])
  fns=[f["address"] for f in fl["result"]["functions"] if f.get("found_by")!="stub"][:4]
  for addr in fns:
    for t in ["native_function_disassemble","native_function_show","native_function_callees_list","native_function_callers_list","native_function_instructions_list","native_function_pseudocode","native_function_references_list","native_function_study"]:
      p=json.dumps({"function":addr})
      a=run([C,"--deep",t.replace('_','-'),s,"--json",p,"--format","json"])
      b=run([R,"call",t,"--target",s,"--params",p])
      if a==b:
        ok+=1; succ+= 0 if "error" in a else 1
      else:
        bad+=1; res.append((s,t,addr,json.dumps(a)[:200],json.dumps(b)[:200]))
print(json.dumps({"compared":ok+bad,"identical":ok,"identical_success":succ,"different":bad}))
for r in res[:8]: print("DIFF",r)
