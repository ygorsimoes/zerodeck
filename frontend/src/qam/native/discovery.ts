/** Discovers the single Steam QAM renderer export used by the native surface adapter. */

import { findComponent } from '../../steam/discovery.ts';
import type { ModuleRegistry } from '../../steam/registry.ts';
import type { NativeQamRenderer } from './adapter.ts';

/** Export names checked, in order, when searching Steam modules for the QAM renderer. */
export const QAM_RENDERER_EXPORTS = ['QuickAccessMenuBrowserView', 'QuickAccessMenu'];

/**
 * Finds the single QAM renderer. `render` is only a placeholder: Steam invokes the patched
 * component itself, so the adapter observes the real render without calling a component manually.
 */
export function discoverNativeQamRenderer(registry: ModuleRegistry): NativeQamRenderer | undefined {
  const entries = registry.modules();
  const candidate =
    findComponent({ modules: () => entries }, { exports: QAM_RENDERER_EXPORTS }) ??
    memoRenderer(entries);
  if (!candidate) return undefined;
  return { candidate, render: () => null };
}

// The SteamOS 3.9.5 client exports the browser view under a minified,
// non-configurable getter. React.memo owns a writable type on that build.
function memoRenderer(entries: ReturnType<ModuleRegistry['modules']>) {
  if (entries.length !== 1) return undefined;
  const item = entries[0];
  if (!item?.exports || typeof item.exports !== 'object') return undefined;
  const matches = [];
  try {
    for (const owner of Object.values(item.exports)) {
      if (owner?.$$typeof !== Symbol.for('react.memo')) continue;
      const descriptor = Object.getOwnPropertyDescriptor(owner, 'type');
      if (!descriptor?.writable || typeof descriptor.value !== 'function') continue;
      if (
        !Function.prototype.toString.call(descriptor.value).includes('QuickAccessMenuBrowserView')
      )
        continue;
      matches.push({
        owner,
        key: 'type',
        descriptor,
        evidence: [`module:${item.id}`, 'memo:QuickAccessMenuBrowserView'],
        confidence: 'low' as const,
      });
    }
  } catch {
    return undefined;
  }
  return matches.length === 1 ? matches[0] : undefined;
}
