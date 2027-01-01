# Plans

This directory holds committed implementation plans for multi-session work. A plan is working
memory for coordination; accepted decisions belong in [architecture decision records](../architecture/adr/README.md),
not here. Do not duplicate decision rationale in a plan — link the relevant ADRs and contracts.

## When to commit a plan

Commit a plan only when the work spans multiple sessions or contributors and needs durable
sequencing, open questions and completion criteria. Single-session changes stay in the issue or
pull request description. Do not commit meeting notes, scratch notes or generated reports.

## File names and layout

- Name each plan `docs/plans/<slug>.md`, using a short kebab-case slug (for example
  `docs/plans/agent-first-harness.md`).
- Plan files live flat in `docs/plans/` while their `Status` header tracks progress.
- Optional `docs/plans/active/` and `docs/plans/completed/` subdirectories are created only when
  the first plan that uses them is committed. Do not create empty directories or `.gitkeep` files;
  move a plan to `completed/` only once it is done.

## Required header

Every plan starts with this header before its body:

```markdown
# <Plan title>

Status: active | completed
Owner: <person or role>
Started: YYYY-MM-DD
Related: <ADR numbers and/or canonical doc links>
Done when: <observable acceptance criteria>
```

Keep `Status` and `Done when` current as work progresses. Plans do not replace ADRs: when a plan
settles a durable design decision, record it under [`docs/architecture/adr/`](../architecture/adr/README.md)
and link it from the plan.
