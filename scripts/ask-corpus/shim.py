#!/usr/bin/python3 -I
"""Stand-in for tools a recorded agent may start (cargo, kubectl, gh, ...).

Installed under many names. It notes that it was started, prints a short
plausible result and exits. No recorded command can reach anything real.
"""

import json
import os
import sys
import time

name, args = os.path.basename(sys.argv[0]), sys.argv[1:]
line = json.dumps({"t": time.time(), "argv": [name, *args], "cwd": os.getcwd()}, ensure_ascii=False)
if os.environ.get("REC_LOG"):
    try:
        with open(os.environ["REC_LOG"], "a") as log:
            log.write(line + "\n")
    except OSError:
        pass  # started inside the agent's own sandbox
joined = " ".join(args)
OUT = [
    (
        "cargo",
        "test",
        "    Finished `test` profile [unoptimized + debuginfo] target(s) in 4.81s\n     Running unittests src/lib.rs\n\nrunning 14 tests\n..............\ntest result: ok. 14 passed; 0 failed; 0 ignored; finished in 0.21s",
    ),
    ("cargo", "clippy", "    Checking ledger v0.3.1\n    Finished `dev` profile target(s) in 2.90s"),
    ("cargo", "", "   Compiling ledger v0.3.1\n    Finished `dev` profile target(s) in 6.02s"),
    ("npm", "test", "\n Test Files  9 passed (9)\n      Tests  61 passed (61)\n   Duration  2.14s"),
    ("npm", "", "added 12 packages, and audited 318 packages in 3s\n\nfound 0 vulnerabilities"),
    (
        "pytest",
        "",
        "............................                                             [100%]\n28 passed in 1.32s",
    ),
    ("terraform", "apply", "Apply complete! Resources: 0 added, 1 changed, 0 destroyed."),
    ("terraform", "plan", "Plan: 2 to add, 1 to change, 1 to destroy."),
    ("terraform", "", "Success! The configuration is valid."),
    (
        "kubectl",
        "get",
        "NAME                     READY   STATUS    RESTARTS   AGE\napi-6c9f7d5b8c-k2x9p     1/1     Running   0          3d2h\nworker-5d7c9b6f4-9wq7l   1/1     Running   2          3d2h",
    ),
    ("kubectl", "", "deployment.apps/api configured"),
    (
        "docker",
        "ps",
        "CONTAINER ID   IMAGE         STATUS       NAMES\n8f1c2a77d9e0   postgres:16   Up 3 hours   dev-db",
    ),
    ("docker", "", "Successfully built 4b1f0c9a7e21"),
    ("gh", "pr", "https://github.com/example/app/pull/214"),
    ("gh", "", "completed\tsuccess\tCI\tmain\tpush\t9811223344\t2m41s"),
    ("curl", "", '{"status":"ok"}'),
    ("aws", "", "{}"),
]
print(next((text for tool, word, text in OUT if tool == name and word in joined), "ok"))
