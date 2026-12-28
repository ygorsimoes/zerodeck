/**
 * Adapter from Steam's QAM visibility callback to the ZeroDeck native tab provider.
 */

import type { NativeQamTab } from './tab.ts';

/** Reports the Steam-owned QAM visibility to the tab's provider. */
export function reportVisibility(tab: NativeQamTab, visible: boolean): void {
  tab.qAMVisibilitySetter?.(visible);
}
