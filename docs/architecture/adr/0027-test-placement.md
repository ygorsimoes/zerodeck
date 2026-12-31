# 0027 — Test placement for Blood and host-language suites

- **Status:** Accepted
- **Date:** 2026-12-31
- **Area:** Repository structure and testing

## Context

Blood discovers `*_tests.blood` and `*_property_tests.blood` test files at package roots: 43 of the
45 workspace packages already keep them there. Two locations diverged (`B28-D-15`):

- `bench/tests/` held ten Blood test files instead of placing them beside the `bench/*.blood`
  modules at the package root.
- `apps/installer/tests/cli_e2e.py` is a Python `unittest` suite exercising the compiled
  `zerodeck-install` binary's presentation contracts (JSON purity, quiet output, `--no-color` and
  TTY color handling).

Host-language end-to-end tests elsewhere live under the owning component's `tests/` directory:
`scripts/tests/dev-terminal.py`, `deploy/update/tests/*.sh`, `hosts/python/tests/*.py`,
`frontend/tests/`, and `website/tests/`. The top-level `tests/` directory holds only shared
fixtures and protocol compatibility data.

## Decision

1. Every Blood package keeps its `*_tests.blood` and `*_property_tests.blood` files at the package
   root. `bench/tests/` is removed and its tests live directly under `bench/`.
2. `apps/installer/tests/cli_e2e.py` stays in place. Python is the intentional host for this
   compiled-CLI end-to-end test, and a package-local `tests/` directory is the repository's
   convention for non-Blood host-language suites owned by one component. The top-level `tests/`
   directory is not used for end-to-end suites. Its caller,
   `deploy/update/tests/security_w4_install_manifest_binding.sh`, keeps invoking the file at this
   path.

## Consequences

- Blood test discovery and inventory follow one rule across all 45 workspace packages.
- The Python installer CLI contracts remain colocated with `apps/installer` and its shell security
  wrapper without introducing a new top-level end-to-end directory.
- Release pin-rewrite deny fixtures and docs refer to `bench/report_tests.blood` and the other
  `bench/*_tests.blood` files at the package root.
