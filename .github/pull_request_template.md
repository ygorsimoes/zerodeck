<!--
  Thank you for contributing to ZeroDeck!
  Please fill out the relevant sections below to help reviewers understand and verify your changes quickly.
-->

## ✨ Summary

<!-- Briefly explain WHAT changed, WHY it is needed, and any key architectural decisions. -->

-

## 🔗 Related Issues

<!-- Link related issues using keywords like "Closes #123" or "Relates to #456". -->

-

## 🏷️ Type of Change

- [ ] 🐛 **Bug fix** — non-breaking fix resolving an unexpected behavior
- [ ] ✨ **New feature** — non-breaking capability or enhancement
- [ ] ♻️ **Refactor / Cleanup** — code quality improvement with no behavior change
- [ ] ⚡ **Performance** — measurable latency, memory, or build-time improvement
- [ ] 🔒 **Security hardening** — auth, path traversal, sandboxing, or dependency audit fix
- [ ] 🐳 **Docker / CI / Tooling** — workflow, container, or build pipeline update
- [ ] 📚 **Documentation** — guides, architecture specs, comments, or templates
- [ ] 💥 **Breaking change** — changes wire protocol, IPC schema, or public APIs

## 🧩 Affected Areas

- [ ] 🩸 **Blood Workspace** (`packages/*`, `apps/*`, `workspace.blood`)
- [ ] 🐍 **Python Plugin Host** (`hosts/python`)
- [ ] 🎮 **Frontend / TypeScript** (`frontend`)
- [ ] 🐳 **Docker / Compose** (`Dockerfile`, `compose.yaml`)
- [ ] ⚙️ **CI / Automation** (`.github/*`, `justfile`, `tools/check-graph.sh`, `.devcontainer/`)

## 🧪 Verification & Quality Checklist

> [!TIP]
> Run `just check` before pushing: it validates Blood, Python, the package graph, frontend, website and release checks inside the same Docker image CI uses. Run `just ci` for the full CI set (Python matrix, infra lint, lifecycle/recovery, runtime smoke test and root-only `test-privileged`).

- [ ] 🩸 **Blood:** `blood check` and `blood test --engine native` pass (Blood `0.0.24`; `blood lint` is advisory only and not a merge gate)
- [ ] 🐍 **Python:** `unittest`, `ruff check hosts/python`, and `pyright --project hosts/python` (strict) pass
- [ ] 🎮 **Frontend:** `pnpm --dir frontend exec biome check .`, `tsc --noEmit`, `build`, and `node --test` pass
- [ ] 🐳 **Docker / CI:** `just ci` passes (when `Dockerfile`, `compose.yaml`, `justfile`, `.devcontainer/` or `.github/**` changed)
- [ ] 🛡️ **Safety & Licensing:** Any FFI/C shim is limited to `packages/platform/*` or the audited `packages/lifecycle/trust_crypto` boundary with explicit symbols and `allow_ffi`; clean-room **MIT** boundaries are strictly respected (no GPL code copied)

## 📸 Optional on-device evidence

<!--
  CI is the primary evidence: `just check` (or `just ci` for infrastructure changes) must pass, and
  the required checks must be green on this commit. Steam Deck / SteamOS validation is optional.
  If you ran the change on a real device, note what you tested and attach evidence (screenshots,
  `journalctl -u zerodeck` output, measurements, Steam/SteamOS build). A reviewer may ask for
  specific on-device evidence for this change; otherwise CI is sufficient.
-->

- On-device validation (optional):
- Steam/SteamOS build and what was tested:
