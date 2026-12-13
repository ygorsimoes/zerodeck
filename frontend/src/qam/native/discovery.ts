import { findComponent } from '../../steam/discovery.ts';
import type { ModuleRegistry } from '../../steam/registry.ts';
import type { NativeQamRenderer } from './adapter.ts';

export const QAM_RENDERER_EXPORTS = ['QuickAccessMenuBrowserView', 'QuickAccessMenu'];

/**
 * Finds the single QAM renderer. `render` is only a placeholder: Steam invokes the patched
 * component itself, so the adapter observes the real render without calling a component manually.
 */
export function discoverNativeQamRenderer(registry: ModuleRegistry): NativeQamRenderer | undefined {
  const candidate = findComponent(registry, { exports: QAM_RENDERER_EXPORTS });
  if (!candidate) return undefined;
  return { candidate, render: () => null };
}
