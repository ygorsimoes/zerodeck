#!/usr/bin/env python3
import json
import pathlib
import sys
import time

root = pathlib.Path("__ROOT__")
args = sys.argv[1:]
if len(args) >= 3 and args[0] == "start" and "zerodeck-admin.service" in args:
    env_path = root / "state" / "admin-apply.env"
    if not env_path.exists():
        sys.stderr.write("missing admin-apply.env\n")
        raise SystemExit(1)
    plan_id = None
    for line in env_path.read_text().splitlines():
        if line.startswith("ZERODECK_ADMIN_PLAN="):
            plan_id = line.split("=", 1)[1]
    plan_path = root / "state" / "admin-plan.json"
    if not plan_path.exists() or plan_id is None:
        sys.stderr.write("missing admin plan\n")
        raise SystemExit(1)
    plan = json.loads(plan_path.read_text())
    now = int(time.time())
    op = {
        "schema": 1,
        "id": plan["operation_id"],
        "plan_id": plan["id"],
        "action": plan["action"],
        "phase": "succeeded",
        "progress": None,
        "message": None,
        "started_at": now,
        "finished_at": now,
        "error": None,
    }
    (root / "state" / "admin-operation.json").write_text(json.dumps(op))
    raise SystemExit(0)
sys.stderr.write("unsupported systemctl invocation\n")
raise SystemExit(1)
