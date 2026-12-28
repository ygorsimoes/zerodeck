/**
 * QAM lifecycle status helpers: the default pre-mount status and a stable key for React effects
 * that must react to every lifecycle change.
 */

import type { QamStatus } from './system/types.ts';

export type { QamPhase, QamStatus, QamSurface } from './system/types.ts';

/** Default state before any surface has attempted to mount. */
export const defaultQamStatus: QamStatus = {
  surface: 'none',
  phase: 'waiting',
  registered: false,
  mounted: false,
  visible: false,
};

/** Stable key for React effects that must react to lifecycle changes. */
export function qamStatusKey(status: QamStatus): string {
  return [
    status.surface,
    status.phase,
    status.registered ? '1' : '0',
    status.mounted ? '1' : '0',
    status.visible ? '1' : '0',
    status.reason ?? '',
  ].join('|');
}
