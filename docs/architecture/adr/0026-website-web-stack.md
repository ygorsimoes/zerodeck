# 0026 — Keep the modern web stack for `website/` (`EXT-16` / `EXT-19`)

- **Status:** Superseded by [0028](0028-blood-web-docs-site.md)
- **Date:** 2026-12-31
- **Area:** Documentation website and CI

## Context

The Blood 0.0.28 native-first audit evaluated two website items:

- **`EXT-16`**: `website/scripts/{sync-docs,generate-badge,check-dist}.mjs` (Node helper scripts).
  `apps/release/website.blood` already provides compiled, tested Blood equivalents under
  `zerodeck-release website <badge|sync-docs|check-dist>`, and `just _check-policy` calls
  `zerodeck-release website badge --check`. However, `.github/workflows/ci.yml` (`website` job) and
  `.github/workflows/pages.yml` run on Node without Blood, `website/package.json` invokes the `.mjs`
  scripts directly, and `website/tests/{brand,sync-docs}.test.ts` import them.
- **`EXT-19`**: Replacing the Astro + Fumadocs + Tailwind + React + TypeScript documentation site
  under `website/` with a custom Blood static site generator built on `pkg/md`.

A prototype Blood static site generator was evaluated during Block B29 and stopped after the owner
confirmed the product direction for the website.

## Decision

1. **Keep the modern web stack for `website/`:** Astro, Fumadocs, Tailwind, React, and TypeScript
   stay. Do **not** port `website/` to a Blood static site generator (`EXT-19` is closed as keep
   external).
2. **Leave `EXT-16` open:** keep `website/scripts/{sync-docs,generate-badge,check-dist}.mjs` and
   their existing CI/Pages/test callers untouched for now. The Blood implementation in
   `apps/release/website.blood` remains available and tested (including `badge --check` in
   `just _check-policy`). Retiring the `.mjs` scripts can be revisited independently once the
   website CI/Pages workflows and test suite are intentionally migrated.
3. **Visual identity:** aligning the site's identity and look & feel with the Blood language site
   (`blood-lang.org`) is tracked as a separate design task, not a toolchain rewrite.

## Consequences

- `website/` retains full Fumadocs search, MDX/React component ergonomics, Tailwind styling,
  TypeScript strict checks, and Playwright browser tests without reimplementing them in Blood.
- `EXT-16` remains a tracked dual implementation (`apps/release/website.blood` and
  `website/scripts/*.mjs`) until CI/Pages/tests migrate.
- No impact on the shipped `zerodeck:runtime` image, which contains neither Node nor `website/`.
