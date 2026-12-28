/**
 * Patches Steam's native QAM renderer to append the ZeroDeck tab.
 *
 * The original renderer always runs first and its errors propagate; only ZeroDeck injection
 * failures are reported through the guard and fallback callback. A generation counter makes
 * retained wrappers inert after restore or replacement.
 */

import { type ComponentCandidate, installPatch, type PatchHandle } from '../../steam/patch.ts';
import type { QamStatus } from '../status.ts';
import type { QamSurfaceAdapter } from '../surface.ts';
import { QamGuard } from './guard.ts';
import { appendTab, createZeroDeckTab, type NativeQamTab } from './tab.ts';

/** Discovered renderer candidate plus the Steam build identity used for failure bounds. */
export interface NativeQamRenderer {
  candidate: ComponentCandidate;
  render(): unknown;
  /** Reliable Steam build identity used to bound repeated structural failures. */
  steamBuild?: string;
}

/** Renderer, panel factory and lifecycle callbacks for one native QAM adapter. */
export interface NativeQamAdapterOptions {
  renderer?: NativeQamRenderer;
  panel: () => unknown;
  steamBuild?: string;
  guard?: QamGuard;
  onFailure?: (reason: string) => void;
  onTransition?: (status: QamStatus) => void;
  onVisibility?: (visible: boolean) => void;
}

/** Native surface adapter exposing its tab definition and current registration state. */
export interface NativeQamAdapter extends QamSurfaceAdapter {
  readonly tab: NativeQamTab;
  readonly registered: boolean;
}

function asRecord(value: unknown): Record<string, unknown> | undefined {
  if (value === null || typeof value !== 'object') return undefined;
  return value as Record<string, unknown>;
}

function readTabs(output: unknown): unknown[] | undefined {
  const element = asRecord(output);
  if (!element) return undefined;
  const props = asRecord(element.props);
  if (props && Array.isArray(props.tabs)) return props.tabs;
  return Array.isArray(element.tabs) ? element.tabs : undefined;
}

function withTabs(output: unknown, tabs: unknown[]): unknown {
  const element = asRecord(output);
  if (!element) return output;
  const props = asRecord(element.props);
  if (props) return { ...element, props: { ...props, tabs } };
  return { ...element, tabs };
}

/**
 * Patches one QAM renderer. The original renderer is always called first and its errors propagate;
 * only failures in the ZeroDeck injection path are reported and turned into the overlay fallback.
 */
export function createNativeQamAdapter(options: NativeQamAdapterOptions): NativeQamAdapter {
  const guard = options.guard ?? new QamGuard();
  let patch: PatchHandle | undefined;
  let registered = false;
  let mounted = false;
  let generation = 0;
  let live = false;

  const tab = createZeroDeckTab({
    content: options.panel(),
    onVisibility: (visible) => {
      if (!live) return;
      options.onVisibility?.(visible);
      options.onTransition?.({
        surface: 'native',
        phase: 'ready',
        registered,
        mounted,
        visible,
      });
    },
  });
  const fail = (reason: string, expected = generation): void => {
    if (expected !== generation) return;
    guard.recordFailure(options.steamBuild);
    const retiring = patch;
    patch = undefined;
    registered = false;
    mounted = false;
    live = false;
    // Retire the whole generation before notifying the host so retained wrappers stay inert even
    // while the fallback mounts.
    generation += 1;
    retiring?.restore();
    options.onFailure?.(reason);
  };
  const prepared = (): QamStatus => ({
    surface: 'native',
    phase: 'prepared',
    registered: false,
    mounted: false,
    visible: false,
  });

  const adapter: NativeQamAdapter = {
    surface: 'native',
    tab,
    get registered() {
      return registered;
    },
    mount(): boolean {
      if (live) return true;
      if (!options.renderer) {
        fail('renderer_missing');
        return false;
      }
      if (!guard.canAttempt(options.steamBuild)) {
        fail('guard_open');
        return false;
      }
      generation += 1;
      const current = generation;
      registered = false;
      mounted = false;
      try {
        const candidate = options.renderer.candidate;
        const original = (candidate.owner as Record<string, unknown>)[candidate.key];
        if (typeof original !== 'function') {
          fail('renderer_invalid', current);
          return false;
        }
        const installed = installPatch(candidate, (original) => {
          return function (this: unknown, ...args: unknown[]): unknown {
            const render = original as (this: unknown, ...values: unknown[]) => unknown;
            if (!live || generation !== current) {
              return render.apply(this, args);
            }
            const output = render.apply(this, args);
            const tabs = readTabs(output);
            if (!tabs) {
              fail('shape_unknown', current);
              return output;
            }
            const next = appendTab(tabs, tab);
            if (!registered && next.length > tabs.length) {
              registered = true;
              guard.recordSuccess();
              options.onTransition?.({
                surface: 'native',
                phase: 'ready',
                registered: true,
                mounted: false,
                visible: false,
              });
            }
            return withTabs(output, next);
          };
        });
        patch = installed;
      } catch {
        fail('patch_not_writable', current);
        return false;
      }
      live = true;
      options.onTransition?.(prepared());
      return true;
    },
    setMounted(value: boolean): void {
      if (!live) return;
      mounted = value;
    },
    unmount(): void {
      generation += 1;
      live = false;
      const retiring = patch;
      patch = undefined;
      retiring?.restore();
      registered = false;
      mounted = false;
    },
  };
  return adapter;
}
