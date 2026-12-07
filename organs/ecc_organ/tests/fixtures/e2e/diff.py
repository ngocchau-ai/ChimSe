import json,subprocess
H="/home/claude/affaan-m/ecc/scripts/hooks/"
JS={"config-protection":H+"config-protection.js","doc-file-warning":H+"doc-file-warning.js","git-push-reminder":H+"pre-bash-git-push-reminder.js"}
RS="/home/claude/ecc_organ/target/release/ecc-organ"
ok=bad=0
for line in open('corpus.jsonl'):
  c=json.loads(line)
  a=subprocess.run(["node",JS[c["hook"]]],input=c["raw"].encode(),capture_output=True)
  b=subprocess.run([RS,"hook",c["hook"]],input=c["raw"].encode(),capture_output=True)
  A=(a.returncode,a.stdout,a.stderr); B=(b.returncode,b.stdout,b.stderr)
  if A==B: ok+=1
  else:
    bad+=1; print("DIFF",c["hook"],c["raw"][:90]); print("  js:",A); print("  rs:",B)
print(f"match={ok} diff={bad}")
