import json,os
base=os.path.abspath('fs/proj')
cp_paths=[base+"/.eslintrc.js",base+"/.ESLINTRC.JS",base+"/new/.eslintrc.js",base+"/biome.json",base+"/eslint.config.base.mjs",base+"/.prettierrc",base+"/src/app.ts","vite.config.ts",base+"/tsconfig.json"]
P=[]
for p in cp_paths:
  P.append(("config-protection",{"tool_name":"Write","tool_input":{"file_path":p}}))
P.append(("config-protection",{"tool_name":"MultiEdit","tool_input":{"file_path":"src/a.ts","edits":[{"file_path":base+"/biome.json"}]}}))
P.append(("config-protection",{"tool_name":"Edit","tool_input":{"file":base+"/.eslintrc.js"}}))
P.append(("config-protection","not json"))
P.append(("config-protection",""))
for p in ["NOTES.md","src/TODO.md","docs/TODO.md","a\\b\\WIP.txt","README.md","skills/x/DRAFT.md",""]:
  P.append(("doc-file-warning",{"tool_name":"Write","tool_input":{"file_path":p}}))
P.append(("doc-file-warning","{bad"))
for c in ["git push","git push origin main --force","git status","echo git  push","mygit push","git pushed","git push",""]:
  P.append(("git-push-reminder",{"tool_name":"Bash","tool_input":{"command":c}}))
P.append(("git-push-reminder","garbage"))
with open('corpus.jsonl','w') as f:
  for h,p in P: f.write(json.dumps({"hook":h,"raw":p if isinstance(p,str) else json.dumps(p)})+"\n")
print(len(P))
