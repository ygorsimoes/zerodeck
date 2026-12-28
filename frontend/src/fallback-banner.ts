/**
 * Dependency-free fallback banner rendered into the visible Steam document.
 *
 * The banner is rendered by the fallback entry and by `index.ts`'s foreign-loader branch when no
 * panel mounted, so it avoids React and reports the failure through a fixed alert element.
 */

import type { QamContext } from './qam/context.ts';

/** Renders the fallback banner into the visible context; a missing context is logged, not guessed. */
export function renderFallback(context: QamContext | null, message: string): void {
  if (!context) {
    console.error(`[ZeroDeck:Fallback] ${message}`);
    return;
  }
  const banner = context.document.createElement('div');
  banner.id = 'zerodeck-fallback';
  banner.setAttribute('role', 'alert');
  banner.style.cssText = [
    'position:fixed',
    'left:16px',
    'bottom:16px',
    'z-index:10003',
    'max-width:420px',
    'padding:10px 14px',
    'border-radius:6px',
    'background:#7a1f1f',
    'color:#fff',
    'font:13px/1.4 sans-serif',
    'box-shadow:0 4px 12px rgba(0,0,0,.5)',
  ].join(';');
  banner.textContent = message;
  context.document.body?.appendChild(banner);
}
