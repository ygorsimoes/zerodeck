import { type ComponentCandidate, installPatch, type PatchHandle } from '../../steam/patch.ts';
import type { QamStatus } from '../status.ts';
import type { QamSurfaceAdapter } from '../surface.ts';
import { QamGuard } from './guard.ts';
import { appendTab, createZeroDeckTab, type NativeQamTab } from './tab.ts';

export interface NativeQamRenderer {
  candidate: ComponentCandidate;
  render(): unknown;
}

export interface NativeQamAdapterOptions {
  renderer?: NativeQamRenderer;
  panel: () => unknown;
  steamBuild?: string;
  guard?: QamGuard;
  onFailure?: (reason: string) => void;
  onTransition?: (status: QamStatus) => void;
  onVisibility?: (visible: boolean) => void;
}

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

  const transition = (status: QamStatus): void => {
    options.onTransition?.(status);
  };
  const tab = createZeroDeckTab({
    content: options.panel(),
    onVisibility: (visible) => {
      options.onVisibility?.(visible);
      transition({
        surface: 'native',
        phase: 'ready',
        registered,
        mounted,
        visible,
      });
    },
  });
  const fail = (reason: string): void => {
    guard.recordFailure(options.steamBuild);
    patch?.restore();
    patch = undefined;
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
      if (!options.renderer) {
        fail('renderer_missing');
        return false;
      }
      if (!guard.canAttempt(options.steamBuild)) {
        fail('guard_open');
        return false;
      }
      try {
        patch = installPatch(options.renderer.candidate, (original) => {
          if (typeof original !== 'function') {
            fail('renderer_invalid');
            return original;
          }
          return (...args: unknown[]) => {
            const output = (original as (...args: unknown[]) => unknown)(...args);
            const tabs = readTabs(output);
            if (!tabs) {
              fail('shape_unknown');
              return output;
            }
            const next = appendTab(tabs, tab);
            if (!registered && next.length > tabs.length) {
              registered = true;
              guard.recordSuccess();
              transition({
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
      } catch {
        fail('patch_not_writable');
        return false;
      }
      transition(prepared());
      return true;
    },
    setMounted(value: boolean): void {
      mounted = value;
    },
    unmount(): void {
      patch?.restore();
      patch = undefined;
      registered = false;
      mounted = false;
    },
  };
  return adapter;
}
