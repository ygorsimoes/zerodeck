/**
 * Injects the ZeroDeck UI stylesheet once from the QAM root.
 *
 * The stylesheet is a plain string rather than a CSS asset because the frontend has no HTML
 * entry or CSS asset loader: Vite would emit a separate CSS file that the daemon never loads.
 */

import type { ReactNode } from 'react';

import { UI_CSS } from './styles.ts';

/** Renders the single `.zd-ui` stylesheet element. */
export function UiStyles(): ReactNode {
  return <style data-zd-ui-styles="true">{UI_CSS}</style>;
}
