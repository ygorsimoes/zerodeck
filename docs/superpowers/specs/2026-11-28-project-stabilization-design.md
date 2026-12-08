# ZeroDeck stabilization and CI design

## Goal

Deliver the loader fixes, compatibility improvements, CI changes, and Steam Deck
testing policy in **one pull request**. CI provides the main evidence for review.
Keep the existing architecture and clean-room contracts while making failures
reproducible and shortening the time to a merge decision.

## Decisions

- **One PR, separate commits.** Prefer small, reviewable commits and run the focused
  checks at each boundary. A wholesale refactor or a separate PR for each subsystem
  would make the work harder to integrate as requested.
- **Keep Docker-first CI and improve its dependency graph.** Moving all jobs to a
  native runner would introduce a second toolchain contract. Making the full VM
  suite required for every PR would put the longest job on the merge path. Keep the
  five required jobs; run the VM independently once its two inputs are available.
- **Hardware testing is optional.** A PR author may use CI as sufficient evidence.
  The PR description is the place for optional physical Steam Deck results if the
  author runs them or the reviewer specifically asks for them on that change.
  Release maintainers may do additional physical validation at their discretion.
  No milestone, merge, release channel, or publication requires it. Remove the
  separate hardware checklist, evidence directory instructions, and bundled copies.
- **Keep current production guarantees.** Stable requires automated Linux/KVM
  qualification for the exact published managed digest, with provenance, signature,
  and immutable identity checks. Testing keeps its existing immutable/provenance
  rules and follows the release API order. No PR workflow publishes, signs, or
  consumes credentials intended for release workflows.

## Delivery

| Area | Outcome |
|---|---|
| Release provenance and CI | The release workflow updates both Rust lockfiles alongside local crate versions. The five checks keep their names and surface prerequisite failures. The Docker smoke exercises the packaged frontend and a Python plugin over WebSocket. The PR VM upgrades from a disposable older fixture to the exact artifact built for the PR. |
| CI performance | Remove the fixture build from `docker` and run it in parallel. Reduce duplicate cache writes and imports, preserve fresh builds on cache misses, and report timing and verified artifact identity. Baseline: 12 successful PR runs, required-check median **4m58s** and P90 **5m55s**; complete workflow median **13m06s** and P90 **14m06s**. Target **≤3m30s median** and **≤4m30s P90** for required checks. These are targets for comparable runs, separate from correctness checks. |
| Frontend lifecycle | Retry a failed bootstrap in the same page, reuse an active mount, and reject stale attempts. Reconcile inventory on connect/reconnect and relevant events. Concurrent observations share in-flight plugin initialization, and obsolete UI instances cannot leave listeners or overwrite the current view. |
| Compatibility and support | Expose backend and frontend failures distinctly in the panel; add the documented API v2 file picker over the existing jailed route; verify the public ESM/legacy contracts with clean-room fixtures. Keep the panel as an in-page overlay. Use fixture results and compatibility reports to prioritize further `DFL` coverage and native Steam QAM integration. |
| Privileged plugins | Keep the default on-disk layout. Provide an explicit, offline administrative adoption path using verified plugin packages and a root-controlled store outside immutable loader generations. Keep plugin identities, data, settings, and order. The authenticated UI cannot authorize privileged code installation, replacement, or removal. |
| Runtime measurement and maintenance | Extend the isolated startup benchmark with reproducible load profiles, record where resource use grows, and extract affected server tests by responsibility with no coverage loss. Defer capacity changes until measurements justify them. |

## Constraints and acceptance

- Follow `AGENTS.md`: MIT clean-room, dependency graph and license policy, SafePath,
  atomic writes, checked archives, privilege drop, socketpair, loopback CORS and auth.
- Rust 1.100.0, stdlib-only Python host ≥3.10, TypeScript with pnpm 12.16.1 and
  `react`, `react/jsx-runtime` and `react-dom` external to the frontend bundle.
- Keep `FULL_SYNC` at-most-once behavior and the distinction between daemon readiness
  and Steam UI readiness. Keep loader activation/rollback behavior and persisted data
  formats unless a task explicitly needs an additive change.
- CI uses public `just` recipes, pinned tools and Actions, least-privilege permissions
  and `persist-credentials: false`. The five protected job IDs and names are stable.
- The single PR runs `just ci` and shows Docker packaging and the Linux/KVM suite passing
  for its final commit. Record measured CI gains separately from estimates. Preserve the
  working tree and current GitHub settings during planning.

## Evidence

- [Representative successful PR run](https://github.com/ygorsimoes/zerodeck/actions/runs/46162874662)
  and [failed automatic release PR run](https://github.com/ygorsimoes/zerodeck/actions/runs/46164047933).
- On `35821e2`, 43 frontend tests passed. Read-only reproductions found Testing selecting
  `v0.9.0` before `v0.10.0`, an unsuccessful bootstrap preventing the next injection in the
  same page, and two simultaneous syncs invoking one factory twice.
- [GitHub required checks and skips](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/troubleshooting-required-status-checks#handling-skipped-but-required-checks),
  [GitHub cache semantics](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching),
  and [Docker build versus Buildx](https://docs.docker.com/build/builders/#difference-between-docker-build-and-docker-buildx-build).
- Public picker reference: [published `@decky/api` 1.1.3 declarations](https://unpkg.com/@decky/api@1.1.3/dist/index.d.ts).
  Do not copy or redistribute external implementation code.
