<div align="center">

<img src="assets/logo.svg" alt="ZeroDeck" width="88" />

# ZeroDeck documentation

**Pick the path that matches what you need. Each topic has one canonical page here; other documents
link to it instead of repeating procedures.**

[Steam Deck guide](guides/steamdeck.md) · [Compatibility](architecture/compatibility-matrix.md) · [Architecture](architecture/adr/README.md) · [Contributing](../CONTRIBUTING.md) · [Security policy](../SECURITY.md)

</div>

## Start here

| I want to… | Go to |
|---|---|
| Install, update, recover or uninstall ZeroDeck on a Steam Deck | [Steam Deck guide](guides/steamdeck.md) |
| Check whether a Decky plugin or Steam client feature is supported | [Compatibility matrix](architecture/compatibility-matrix.md) |
| Understand performance numbers and how to reproduce them | [Performance budgets](architecture/performance-budget.md) |
| Set up the development environment or open a PR | [CONTRIBUTING.md](../CONTRIBUTING.md) |
| Build and run ZeroDeck locally with one command | [Developer quickstart](guides/developer-quickstart.md) |
| Review the completed Rust → Blood `0.0.22` migration | [Final migration report](migration/final-report.md) |
| Report a security issue | [SECURITY.md](../SECURITY.md) |
| Publish a release, sign a channel or qualify a candidate | [Release and channel runbook](../deploy/update/RELEASE.md) |

## Using ZeroDeck

| Page | What it answers |
|---|---|
| [Steam Deck guide](guides/steamdeck.md) | Installation, first use, Gaming Mode, updates, previews, rollback, diagnostics, uninstall and what is preserved. |
| [Compatibility matrix](architecture/compatibility-matrix.md) | Which Decky contracts are tested, partial or not yet supported, and the test evidence for each row. |
| [Performance budgets](architecture/performance-budget.md) | Engineering budgets, measured baseline, concurrency caps and measurement commands. |
| [Security policy](../SECURITY.md) | Supported versions, private vulnerability reporting, implemented protections and residual risks. |

## Architecture and reference

| Page | What it defines |
|---|---|
| [Architecture overview](architecture/overview.md) | Workspace layout, decisions versus I/O adapters, trust boundaries and recovery. |
| [Wire and plugin protocol](architecture/wire-protocol.md) | HTTP/WebSocket routes, authentication, plugin IPC, manifests and worker environment. |
| [Plugin frontend ABI](architecture/plugin-frontend-abi.md) | Browser contract for Decky plugin bundles and the clean-room `@decky/ui` subset. |
| [Threat model](architecture/threat-model.md) | Assets, actors, trust boundaries, mitigations and residual risks. |
| [Preview descriptors](architecture/preview-descriptors.md) | Descriptor, signed index, bundle import, activation and offline return. |
| [Steam UI bridge](architecture/steam-ui-bridge.md) | Runtime discovery, QAM renderer contract, patch ownership and fallback. |
| [QAM probe](architecture/qam-probe.md) | Development-only CDP capture, sanitization and fixtures. |
| [QAM physical QA](architecture/qam-qa.md) | Acceptance matrix for a physical Steam Deck and Polkit prompt. |
| [Architecture decision records](architecture/adr/README.md) | Durable records of decisions that shape the loader and its release process. |

## Operating and releasing

| Page | Audience |
|---|---|
| [Manual archive guide](../deploy/update/README.md) | Someone who extracted a release tarball and needs the included binaries and docs. |
| [Release and channel runbook](../deploy/update/RELEASE.md) | Maintainers publishing releases, signing channels, qualifying candidates and recovering installations. |
| [Lifecycle stabilization plan](guides/lifecycle-stabilization.md) | Maintainers tracking implementation, candidate qualification and promotion gates. |
| [Container qualification ADR](architecture/adr/0016-container-qualification.md) | Why release qualification runs the packaged lifecycle suite inside the pinned Docker image. |

## Contributing

| Page | What it covers |
|---|---|
| [CONTRIBUTING.md](../CONTRIBUTING.md) | Development environment, `just` recipes, CI jobs, commit conventions and pull requests. |
| [Developer quickstart](guides/developer-quickstart.md) | Build-from-main quickstart (`scripts/dev-run.sh`), checks and troubleshooting. |
| [Final migration report](migration/final-report.md) | Rust → Blood `0.0.22` migration summary, verified numbers, accepted risks and CI handoff. |
| [CI status](migration/ci-status.md) | Pinned Blood image toolchain, `just check-blood` pipeline and per-package test status. |
| [Repository layout map](migration/layout.md) | Directory-to-package map, capabilities, C shims and open TODOs. |
| [AGENTS.md](../AGENTS.md) | Mandatory rules and invariants for AI coding agents and automated contributors. |
| [Code of Conduct](../CODE_OF_CONDUCT.md) | Community expectations. |
| [Architecture decisions](architecture/adr/README.md) | Context, decision and consequences for accepted designs. |

## Documentation rules

- Every command shown to users must be exercised by a test or by the release smoke check.
- A compatibility row must name the test suite that fails when the contract regresses.
- The README is the landing page; the Steam Deck guide owns user procedures; the release runbook owns
  maintainer operations. Link to a canonical page instead of duplicating it.
- Accepted ADRs are not rewritten. Add a new ADR when a design changes and update the reference page.
- `just docs-links` checks relative paths, local anchors and required pages, including the
  documentation packaged inside a release archive.
