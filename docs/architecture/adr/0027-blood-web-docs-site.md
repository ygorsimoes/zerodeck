# 0027 — Blood Web replaces Astro and Fumadocs for the website

- **Status:** Accepted
- **Date:** 2027-01-01
- **Supersedes:** [0026](0026-website-web-stack.md)
- **Area:** Documentation website and CI

## Context

The [Blood-first direction](../overview.md) makes Blood the default implementation language for
ZeroDeck, yet the documentation website still required Node, Astro, Fumadocs, React, Tailwind and a
separate MDX pipeline to build and typecheck. The audit of that stack left two open items:
`EXT-16` (Node helper scripts duplicating Blood tooling) and `EXT-19` (replacing Astro + Fumadocs
with a Blood static site generator). [ADR 0026](0026-website-web-stack.md) kept the modern web stack
while those items stayed open. The Blood Web stack now provides a static builder, typed head,
hashed assets and a Pagefind indexer, and `apps/website` already renders the full documentation set
as Tier 0/1 HTML with no framework JavaScript.

## Decision

1. **Build the website with Blood Web.** `apps/website` (`website.main`) constructs a `web.build.Site`
   from canonical Markdown rendered through `pkg/md` and highlighted with `pkg/syntax`, pinned by
   exact commit SHA in `package.lock`.
2. **Index search with Pagefind.** The pinned standalone Pagefind binary
   (`tools/website-assets/pagefind.env`, SHA-256 verified) indexes `website/dist-blood` after the
   Blood build; the search `<dialog>` loads the Pagefind bundle lazily on first open.
3. **Deploy to GitHub Pages from `website/dist-blood`.** CI and `.github/workflows/pages.yml` build and
   validate the Blood output, then publish it with the existing SHA-pinned Actions and minimal
   permissions.
4. **Remove Astro and Fumadocs.** Delete `website/src/**`, the Astro config and TypeScript package,
   the Node helper scripts, and the Astro workspace entry. Keep the site asset expectations in the
   Playwright and Node tests adapted to the Blood output.

## Consequences

- The site is Tier 0/1 only: no Node build step, no framework or WASM islands, no React/Tailwind
  runtime, and only the small `blood-tap` script for copy/theme interactions plus lazy Pagefind
  assets when search opens.
- The website build, Pagefind index and post-deploy smoke run on the pinned Blood/dev toolchain and
  the repository's existing Docker and GitHub Actions pins.
- The badge, docs sync and dist checks have one canonical Blood implementation; `EXT-16` is closed.
- `just check-website` runs Biome on the remaining tests, the Blood static build, Pagefind indexing,
  the exported-dist checks and the Playwright suite.
- Follow-up: add Tier 2 islands only if a concrete interactive widget needs client-side state; the
  current site deliberately does not use them.
