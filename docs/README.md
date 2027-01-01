<div align="center">

<img src="assets/logo.svg" alt="ZeroDeck" width="88" />

# ZeroDeck documentation

**Pick the path that matches what you need. Each topic has one canonical page here; other documents
link to it instead of repeating procedures.**

[Steam Deck guide](guides/steamdeck.md) · [Compatibility](architecture/compatibility-matrix.md) · [Architecture](architecture/overview.md) · [Contributing](../CONTRIBUTING.md) · [Security policy](../SECURITY.md)

</div>

## Start here

| I want to… | Go to |
|---|---|
| Install, update, recover or uninstall ZeroDeck on a Steam Deck | [Steam Deck guide](guides/steamdeck.md) |
| Check whether a Decky plugin or Steam client feature is supported | [Compatibility matrix](architecture/compatibility-matrix.md) |
| Understand performance numbers and how to reproduce them | [Performance budgets](architecture/performance-budget.md) |
| Set up the development environment or open a PR | [CONTRIBUTING.md](../CONTRIBUTING.md) |
| Build and run ZeroDeck locally with one command | [Contributor quickstart](guides/quickstart.md) |
| Run checks, use Blood policy tools, probe CEF, or test plugins | [Development guide](guides/development.md) |
| Fix port, frontend, CEF, Blood cache, or SteamOS setup issues | [Troubleshooting](guides/troubleshooting.md) |
| Report a security issue | [SECURITY.md](../SECURITY.md) |
| Publish a release, sign a channel or qualify a candidate | [Release and channel runbook](../deploy/update/RELEASE.md) |

## Using ZeroDeck

| Page | What it answers |
|---|---|
| [Steam Deck guide](guides/steamdeck.md) | Installation, first use, Gaming Mode, updates, previews, rollback, diagnostics, uninstall and what is preserved. |
| [Compatibility matrix](architecture/compatibility-matrix.md) | Which Decky contracts are tested, partial or not yet supported, and the test evidence for each row. |
| [Performance budgets](architecture/performance-budget.md) | Engineering budgets, reference measurements, concurrency caps and measurement commands. |
| [Security policy](../SECURITY.md) | Supported versions, private vulnerability reporting, implemented protections and residual risks. |

## Architecture and reference

| Page | What it defines |
|---|---|
| [Architecture overview](architecture/overview.md) | Workspace layout, decisions versus I/O adapters, trust boundaries and recovery. |
| [Wire and plugin protocol](architecture/wire-protocol.md) | HTTP/WebSocket routes, authentication, plugin IPC, manifests and worker environment. |
| [Plugin frontend ABI](architecture/plugin-frontend-abi.md) | Browser contract for Decky plugin bundles and the clean-room `@decky/ui` subset. |
| [Threat model](architecture/threat-model.md) | Assets, actors, trust boundaries, mitigations and residual risks. |
| [Preview descriptors](architecture/preview-descriptors.md) | Descriptor, signed index, selection, activation and offline return. |
| [Steam UI bridge](architecture/steam-ui-bridge.md) | Runtime discovery, QAM renderer contract, patch ownership and fallback. |
| [QAM probe](architecture/qam-probe.md) | Development-only CDP capture, sanitization and fixtures. |
| [QAM physical QA](architecture/qam-qa.md) | Acceptance matrix for a physical Steam Deck and Polkit prompt. |
| [Blood catalog and language survey](architecture/blood-catalog.md) | Historical snapshot of Blood `std`/`pkg` usage and kept-custom boundaries; binding decisions live in the ADRs. |
| [Architecture decision records](architecture/adr/README.md) | Durable records of decisions that shape the loader and its release process. |

## Operating and releasing

| Page | Audience |
|---|---|
| [Manual archive guide](../deploy/update/README.md) | Someone who extracted a release tarball and needs the included binaries and docs. |
| [Release and channel runbook](../deploy/update/RELEASE.md) | Maintainers publishing releases, signing channels, qualifying candidates and recovering installations. |
| [Container qualification ADR](architecture/adr/0016-container-qualification.md) | Why release qualification runs the packaged lifecycle suite inside the pinned Docker image. |

## Contributing

| Page | What it covers |
|---|---|
| [CONTRIBUTING.md](../CONTRIBUTING.md) | Development environment, `just` recipes, CI jobs, commit conventions and pull requests. |
| [Contributor quickstart](guides/quickstart.md) | Linear clone, run, verify, and stop guide (Steam Deck first, then Docker). |
| [Development guide](guides/development.md) | Runtime matrix, `./scripts/dev` reference, `just` recipes, policy tools, DTO regen, QAM probe, and plugins. |
| [Troubleshooting](guides/troubleshooting.md) | Symptom-to-fix table for port 1337, frontend 404s, CEF states, Blood cache, SteamOS, and `docs-links`. |
| [Plans](plans/README.md) | When and how to commit a multi-session plan, its required header, and where decisions belong. |
| [AGENTS.md](../AGENTS.md) | Mandatory rules and invariants for AI coding agents and automated contributors. |
| [Code of Conduct](../CODE_OF_CONDUCT.md) | Community expectations. |
| [Architecture decisions](architecture/adr/README.md) | Context, decision and consequences for accepted designs. |

## Documentation rules

- Prefer `just` recipes for documented commands: recipe logic is tested and shared across Docker,
  native and CI runs. Link canonical data pages (for example [performance budgets](architecture/performance-budget.md))
  for numbers instead of copying volatile measurements.
- Run `just docs-links` when adding, moving or renaming a page or heading; it checks relative
  paths, local anchors and required pages.
- A compatibility row must name the test suite that fails when the contract regresses.
- The README is the landing page; the Steam Deck guide owns user procedures; the release runbook owns
  maintainer operations. Link to a canonical page instead of duplicating it.
- Accepted ADRs are not rewritten. Add a new ADR when a design changes and update the reference page.
- The manual archive is checked separately by `just test-release-package <archive>`, which runs
  the same link check on the packaged documentation.
