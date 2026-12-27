#!/usr/bin/env python3
import json
import os
import pathlib
import sys
import time

args = sys.argv[1:]
root = None
if "--root" in args:
    idx = args.index("--root")
    root = args[idx + 1]
    del args[idx : idx + 2]
if not root:
    root = os.environ.get("ZERODECK_UPDATE_ROOT", "/home/.zerodeck")
root = pathlib.Path(root)
state = root / "state"


def fail(message):
    sys.stderr.write(message + "\n")
    raise SystemExit(1)


if not args:
    fail("missing command")

if args[0] == "update":
    if "--check-only" in args:
        sys.stdout.write("{}")
        raise SystemExit(0)
    fail("unsupported update")

if args[0] != "admin":
    fail("unsupported command")
if len(args) < 2:
    fail("missing admin action")

action = args[1]
plan_path = state / "admin-plan.json"

if action == "capabilities":
    sys.stdout.write(json.dumps({
        "schema": 1,
        "admin": True,
        "version": "0.1.7",
        "commands": ["plan", "authorize", "apply", "apply-env", "verify", "operation", "cancel", "status", "check"],
    }))
    raise SystemExit(0)

if action == "plan":
    if len(args) < 3:
        fail("missing plan action")
    kind = args[2]
    if kind == "switch":
        if len(args) < 4:
            fail("missing switch target")
        tgt = args[3]
        if tgt in ("stable", "beta"):
            action_obj = {"kind": "switch", "target": {"kind": tgt}}
            version = "0.2.0" if tgt == "stable" else "0.2.1"
            channel = tgt
        else:
            if tgt.startswith("v"):
                tgt = tgt[1:]
            action_obj = {"kind": "switch", "target": {"kind": "exact_version", "version": tgt}}
            version = tgt
            channel = None
        target = {"version": version, "channel": channel, "digest": "b" * 64, "host_digest": None, "preview": None}
    elif kind == "upgrade":
        channel = args[3] if len(args) > 3 and not args[3].startswith("--") else None
        action_obj = {"kind": "upgrade", "channel": channel}
        target = {"version": "0.2.0", "channel": "stable", "digest": "b" * 64, "host_digest": None, "preview": None}
    elif kind == "rollback":
        action_obj = {"kind": "rollback"}
        target = None
    elif kind == "uninstall":
        action_obj = {"kind": "uninstall"}
        target = None
    else:
        fail("unsupported admin plan action")
    now = int(time.time())
    plan = {
        "schema": 1,
        "id": "11111111-1111-4111-8111-111111111111",
        "operation_id": "22222222-2222-4222-8222-222222222222",
        "action": action_obj,
        "from": None,
        "target": target,
        "source_generation": ("a" * 64 if kind == "rollback" else None),
        "source_anchor": None,
        "authorization": "cli-only",
        "created_at": now,
        "expires_at": now + 300,
        "authorized_at": None,
        "consumed": False,
    }
    state.mkdir(parents=True, exist_ok=True)
    plan_path.write_text(json.dumps(plan))
    sys.stdout.write(json.dumps(plan))
    raise SystemExit(0)

if action == "check":
    sys.stdout.write(json.dumps({
        "update": {"schema": 1, "checked_at": 1700000000, "channel": "stable", "outcome": "never"},
        "operation": None,
    }))
    raise SystemExit(0)

if action == "verify":
    if "--plan" not in args:
        fail("missing --plan")
    pid = args[args.index("--plan") + 1]
    if not plan_path.exists():
        fail("no admin plan is stored")
    plan = json.loads(plan_path.read_text())
    if plan.get("id") != pid:
        fail("stored plan mismatch")
    if "--require-authorization" in args and plan.get("authorized_at") is None:
        fail("authorization required")
    if plan.get("consumed", False) or int(time.time()) >= int(plan.get("expires_at", 0)):
        fail("admin plan expired or consumed")
    sys.stdout.write(json.dumps(plan))
    raise SystemExit(0)

if action == "authorize":
    if "--plan" not in args:
        fail("missing --plan")
    pid = args[args.index("--plan") + 1]
    if not plan_path.exists():
        fail("no admin plan is stored")
    plan = json.loads(plan_path.read_text())
    if plan.get("id") != pid:
        fail("stored plan mismatch")
    if plan.get("authorized_at") is None:
        plan["authorized_at"] = int(time.time())
        plan_path.write_text(json.dumps(plan))
    sys.stdout.write(json.dumps(plan))
    raise SystemExit(0)

if action == "cancel":
    if len(args) < 3:
        fail("missing plan id")
    pid = args[2]
    cancelled = False
    if plan_path.exists():
        plan = json.loads(plan_path.read_text())
        if plan.get("id") == pid and not plan.get("consumed", False):
            plan_path.unlink()
            cancelled = True
    sys.stdout.write(json.dumps({"cancelled": cancelled, "plan": pid}))
    raise SystemExit(0)

fail("unsupported admin action " + action)
