/**
 * Architecture boundaries for the frontend source tree.
 *
 * Only the rules that carry real layering constraints live here; formatting, dead-code detection
 * and cycle checks are covered once each. Run from `frontend/`: `depcruise --config
 * .dependency-cruiser.cjs src`.
 */
module.exports = {
  forbidden: [
    {
      name: 'no-circular',
      comment:
        'Runtime import cycles are forbidden; type-only back-edges in the QAM view/panel graph are allowed.',
      severity: 'error',
      from: { path: '^src/' },
      to: { circular: true, viaOnly: { dependencyTypesNot: ['type-only'] } },
    },
    {
      name: 'protocol-is-leaf',
      comment: 'Wire protocol/DTO modules may not import UI, QAM, Decky or Steam runtime code.',
      severity: 'error',
      from: { path: '^src/protocol/' },
      to: { path: '^src/(?!protocol/)' },
    },
    {
      name: 'steam-is-low-level',
      comment: 'Steam runtime/bridge modules must not import app layers.',
      severity: 'error',
      from: { path: '^src/steam/' },
      to: { path: '^src/(qam|decky|ui|protocol)/' },
    },
    {
      name: 'ui-is-presentational',
      comment: 'ZeroDeck UI primitives may not depend on app/runtime/protocol layers.',
      severity: 'error',
      from: { path: '^src/ui/' },
      to: { path: '^src/(qam|decky|steam|protocol)/' },
    },
    {
      name: 'no-external-runtime-imports',
      comment:
        'Browser source may import only Steam-supplied react/react-dom (mapped to globals by Vite); no other npm or Node builtin runtime imports.',
      severity: 'error',
      from: { path: '^src/' },
      to: {
        dependencyTypes: ['npm', 'npm-dev', 'npm-peer', 'npm-optional', 'core'],
        pathNot: 'node_modules/(react|react-dom)(/|$)',
      },
    },
  ],
  options: {
    tsConfig: { fileName: 'tsconfig.json' },
    tsPreCompilationDeps: 'specify',
    doNotFollow: { path: 'node_modules' },
    skipAnalysisNotInRules: true,
  },
};
