/**
 * Read-only discovery of Steam component exports in a bounded module registry.
 *
 * Discovery only inspects descriptors; patching is a separate transactional step in `patch.ts`.
 */

import type { ComponentCandidate } from './patch.ts';
import type { ModuleRegistry } from './registry.ts';

/** Export names that may satisfy one component discovery request. */
export interface ComponentContract {
  exports: string[];
}

function asRecord(value: unknown): Record<string, unknown> | undefined {
  if (value === null || typeof value !== 'object') return undefined;
  return value as Record<string, unknown>;
}

/**
 * Finds exactly one candidate export. Zero or multiple matches return `undefined`; guessing would
 * make the patch depend on module enumeration order.
 */
export function findComponent(
  registry: ModuleRegistry,
  contract: ComponentContract,
): ComponentCandidate | undefined {
  const candidates: ComponentCandidate[] = [];
  for (const module of registry.modules()) {
    const exports = asRecord(module.exports);
    if (!exports) continue;
    for (const name of contract.exports) {
      const descriptor = Object.getOwnPropertyDescriptor(exports, name);
      if (!descriptor) continue;
      if (descriptor.value === undefined && typeof descriptor.get !== 'function') continue;
      candidates.push({
        owner: exports,
        key: name,
        descriptor,
        evidence: [`export:${name}`, `module:${module.id}`],
        confidence: descriptor.writable ? 'high' : 'low',
      });
    }
  }
  return candidates.length === 1 ? candidates[0] : undefined;
}
