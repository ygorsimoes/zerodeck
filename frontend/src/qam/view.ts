/**
 * Read-only QAM panel view for plugins, updates, diagnostics and administration status.
 *
 * Pure React rendering with no RPC or persistence: every action is a callback supplied by
 * {@link QamApp}. Native and overlay variants share the same tree; native omits fixed positioning
 * and the floating toggle.
 */

import { createElement, Fragment, type ReactNode, useEffect, useRef } from 'react';

import { Button, UiStyles } from '../ui/index.ts';
import { PanelBoundary } from './boundary.ts';
import { DiagnosticsPanel } from './diagnostics/panel.ts';
import { focusElement } from './focus.ts';
import type { QamSurface } from './native.ts';
import { renderPlugins } from './plugins/panel.ts';
import { SystemPanel } from './system/panel.ts';
import type { AdminOperation, AdminPlan, ReleaseTarget, SystemStatus } from './system/types.ts';

/** Render variant: the native tab has no page overlay positioning or floating toggle. */
type QamVariant = 'native' | 'overlay';

/** Plugin row combining the backend summary with its loaded definition and errors. */
export interface QamPluginEntry {
  name: string;
  version?: string | null;
  state: string;
  disabled: boolean;
  passive?: boolean;
  content?: ReactNode;
  error?: string;
  failureReason?: string | null;
}

/** One plugin worker health sample from `zerodeck/health`. */
export interface QamHealthEntry {
  name: string;
  state: string;
  pid?: number | null;
  rss_bytes?: number | null;
  cpu_seconds?: number | null;
}

/** Version, digest and channel of the update offered by the last check. */
interface QamAvailableUpdate {
  version: string;
  digest: string;
  channel: string;
}

/** Last signed update check, including outcome, expiry and failure code. */
export interface QamUpdateStatus {
  outcome: 'available' | 'up_to_date' | 'failed' | 'never' | 'unreadable';
  checked_at?: number;
  channel?: string;
  valid_until?: number | null;
  available?: QamAvailableUpdate | null;
  failure?: string | null;
}

/** Installed ZeroDeck identity and host readiness reported alongside the update status. */
export interface QamInstalledInfo {
  version: string;
  build_id: string;
  safe_mode: boolean;
  python_host_ready: boolean;
}

/** SteamOS data read from `os-release` by the daemon. */
interface QamSteamOsRelease {
  id: string;
  version_id?: string | null;
  build_id?: string | null;
  variant_id?: string | null;
  release_type?: string | null;
}

/** Host OS and Steam client state reported alongside `/cef/status`. */
export interface QamSteamEnvironment {
  os?: QamSteamOsRelease | null;
  client_channel?: string | null;
  client_running: boolean;
  cef_marker?: 'present' | 'absent' | 'invalid' | 'unknown' | null;
}

/** Panel area. `system` holds Updates and Diagnostics and works without plugins. */
export type QamTab = 'plugins' | 'system';

/** Presentation severity for the update status summary. */
type UpdateTone = 'ok' | 'warn' | 'error';

/** Rendered update summary: headline, supporting detail and severity tone. */
interface UpdateSummary {
  headline: string;
  detail: string;
  tone: UpdateTone;
}

/** Complete view contract; all state is injected and every mutation is delegated to a callback. */
export interface QamViewProps {
  open: boolean;
  plugins: QamPluginEntry[];
  selected?: string;
  errors: Array<{ name: string; error: string }>;
  cefState: string;
  tab?: QamTab;
  busy?: string;
  /** Last action failure for the selected plugin, shown instead of only in the console. */
  actionError?: { name: string; message: string } | null;
  /** Per-plugin worker resources from `zerodeck/health`. */
  health?: Record<string, QamHealthEntry>;
  /** Last signed update check reported by `zerodeck/update_status`; `null` when unreachable. */
  update?: QamUpdateStatus | null;
  /** Installed identity from the same route; absent while the daemon is unreachable. */
  installed?: QamInstalledInfo | null;
  /** Host OS and Steam client channel from `/cef/status`. */
  steamEnvironment?: QamSteamEnvironment | null;
  /** Module system the injected bootstrap found: `globals`, `webpack`, `esm` or `unknown`. */
  steamStrategy?: string;
  /** Non-empty when the bootstrap hit a Steam runtime error despite mounting diagnostics. */
  steamBootstrapError?: string;
  /** Surface the panel mounted into: Steam's Quick Access Menu or the page overlay. */
  surface?: QamSurface;
  /** Render variant; native removes fixed positioning and the floating toggle. */
  variant?: QamVariant;
  /** Typed administration status for the ZeroDeck area. */
  systemStatus?: SystemStatus | null;
  systemOperation?: AdminOperation | null;
  systemPlan?: AdminPlan | null;
  systemPlanId?: string | null;
  systemAuthorization?: string | null;
  systemBusy?: boolean;
  onSystemCheck?: () => void;
  onSystemPlanUpgrade?: () => void;
  onSystemApply?: () => void;
  onSystemCancel?: () => void;
  onSystemSwitch?: (target: ReleaseTarget) => void;
  onSystemRollback?: () => void;
  onSystemUninstall?: () => void;
  /** Milliseconds used to judge whether a check expired; tests pin it, the app passes `Date.now()`. */
  now?: number;
  onToggleOpen: () => void;
  onOpenTab?: (tab: QamTab) => void;
  onSelect: (name: string) => void;
  /** Returns from a plugin's detail to the list. */
  onBack?: () => void;
  onTogglePlugin: (plugin: QamPluginEntry) => void;
  onReload: (name: string) => void;
  /** Opens the local package picker. */
  onInstallLocal?: () => void;
  /** Removes a plugin after confirmation. */
  onUninstall?: (name: string) => void;
  /** Moves a plugin in `pluginOrder`; omitted when ordering is unavailable. */
  onMove?: (name: string, direction: -1 | 1) => void;
}

/** Stable UTC rendering: the panel never guesses the Deck's timezone. */
function formatCheckedAt(seconds: number | undefined | null): string | null {
  if (typeof seconds !== 'number' || !Number.isFinite(seconds)) return null;
  const milliseconds = seconds * 1000;
  // Outside the ECMAScript date range `toISOString()` throws and would unmount the panel.
  if (!Number.isFinite(milliseconds) || Math.abs(milliseconds) > 8.64e15) return null;
  const date = new Date(milliseconds);
  if (Number.isNaN(date.getTime())) return null;
  return `${date.toISOString().slice(0, 16).replace('T', ' ')} UTC`;
}

function describeFailure(code: string | null | undefined): string {
  switch (code) {
    case 'unreachable':
      return 'channel unreachable';
    case 'rejected':
      return 'response rejected';
    case 'expired':
      return 'authorization expired';
    case 'invalid':
      return 'invalid local state';
    default:
      return 'unknown failure';
  }
}

type CheckValidity = 'valid' | 'expired' | 'unknown' | 'clock';

/**
 * Judges whether a check still supports a claim. A check without an expiry, or one dated after the
 * device clock (a Deck that booted before NTP), cannot confirm anything.
 */
function checkValidity(update: QamUpdateStatus, nowMs: number): CheckValidity {
  if (!Number.isFinite(nowMs)) return 'unknown';
  if (typeof update.checked_at === 'number' && Number.isFinite(update.checked_at)) {
    if (nowMs < update.checked_at * 1000) return 'clock';
  }
  if (typeof update.valid_until !== 'number' || !Number.isFinite(update.valid_until)) {
    return 'unknown';
  }
  return update.valid_until * 1000 <= nowMs ? 'expired' : 'valid';
}

function validityHint(validity: CheckValidity, action: string): string {
  switch (validity) {
    case 'expired':
      return `This result has expired; ${action} before installing.`;
    case 'unknown':
      return `The validity of this check is not recorded; ${action} before installing.`;
    case 'clock':
      return `The device clock is behind this check; ${action} to obtain a trusted result.`;
    default:
      return '';
  }
}

/**
 * Describes the last signed check. A missing, unreadable or expired check is never rendered as
 * "up to date": the installed generation is only claimed current while the authorization holds.
 */
function describeUpdate(update: QamUpdateStatus | null | undefined, nowMs: number): UpdateSummary {
  if (!update) {
    return {
      headline: 'Update status unavailable',
      detail:
        'The daemon did not answer the update check. Plugins remain available; try reopening the panel.',
      tone: 'warn',
    };
  }
  const checked = formatCheckedAt(update.checked_at);
  const validity = checkValidity(update, nowMs);
  switch (update.outcome) {
    case 'available': {
      const release = update.available;
      const channel = release?.channel ?? update.channel ?? 'unknown';
      return {
        headline: release
          ? `Version ${release.version} available on the ${channel} channel`
          : 'Update available',
        detail:
          `Checked at ${checked ?? 'unknown date'}. To install, prepare the plan in the panel and authorize it in Desktop Mode. ${validityHint(validity, 'Run `zerodeckctl update --check-only` again')}`.trim(),
        tone: validity === 'valid' ? 'ok' : 'warn',
      };
    }
    case 'up_to_date':
      if (validity !== 'valid') {
        return {
          headline: 'Cannot confirm that the version is up to date',
          detail:
            `Checked at ${checked ?? 'unknown date'}, but ${validityHint(validity, 'run `zerodeckctl update --check-only` again')}`.trim(),
          tone: 'warn',
        };
      }
      return {
        headline: `You are on the latest version of the ${update.channel ?? 'unknown'} channel`,
        detail: `Checked at ${checked ?? 'unknown date'}.`,
        tone: 'ok',
      };
    case 'failed':
      return {
        headline: `The last check failed (${describeFailure(update.failure)})`,
        detail: `Attempt at ${checked ?? 'unknown date'}. Run \`zerodeckctl update --check-only\` to record a new result.`,
        tone: 'error',
      };
    case 'unreadable':
      return {
        headline: 'Could not read the last check',
        detail:
          'The update state file could not be used (missing, unreadable, or incompatible). Run `zerodeckctl update --check-only` again.',
        tone: 'warn',
      };
    default:
      return {
        headline: 'No check recorded',
        detail:
          'This ZeroDeck has not recorded an update check yet. Automatic checks are not enabled by default; run `zerodeckctl update --check-only` in Desktop Mode.',
        tone: 'warn',
      };
  }
}

const QAM_CSS = `
.zerodeck-qam-toggle{position:fixed;right:16px;bottom:16px;z-index:10002;min-height:var(--zd-control-min-height,44px);background:var(--zd-color-accent,#1b6fa8);color:var(--zd-color-on-accent,#fff);border:0;border-radius:16px;padding:8px 14px;font:inherit;cursor:pointer}
.zerodeck-qam-panel{position:fixed;right:0;top:0;bottom:0;width:min(360px,100vw);max-width:100vw;z-index:10001;background:#1b2838;color:#c6d4df;box-shadow:-4px 0 12px rgba(0,0,0,.5);display:flex;flex-direction:column;font:14px/1.35 sans-serif}
.zerodeck-qam-native .zerodeck-qam-panel{position:static;width:100%;height:100%;box-shadow:none}
.zerodeck-qam-native-landing{display:flex;flex-direction:column;align-items:flex-start;gap:8px;padding:12px;color:#c6d4df}
.zerodeck-qam-native-landing button{background:var(--zd-color-accent,#1b6fa8);color:var(--zd-color-on-accent,#fff);border:0;border-radius:4px;padding:6px 10px;cursor:pointer}
.zerodeck-qam-panel :focus-visible{outline:2px solid var(--zd-color-focus,#66c0f4);outline-offset:2px}
.zerodeck-qam-header{display:flex;align-items:center;justify-content:space-between;padding:12px;border-bottom:1px solid #2a475e}
.zerodeck-qam-tabs{display:flex;gap:8px;padding:8px 12px;border-bottom:1px solid #2a475e}
.zerodeck-qam-tabs button{flex:1;background:#2a475e;color:#c6d4df;border:0;border-radius:4px;padding:6px 8px;cursor:pointer}
.zerodeck-qam-tabs button[aria-selected="true"]{background:var(--zd-color-accent,#1b6fa8);color:var(--zd-color-on-accent,#fff)}
.zerodeck-qam-plugin-list{list-style:none;margin:0;padding:0;display:flex;flex-direction:column;gap:4px}
.zerodeck-qam-plugin-list button{display:flex;align-items:center;justify-content:space-between;gap:8px;width:100%;background:#2a475e;color:#c6d4df;border:0;border-radius:4px;padding:8px;cursor:pointer;text-align:left}
.zerodeck-qam-plugin-list button:hover{background:#32516a}
.zerodeck-qam-plugin-state{font-size:12px;opacity:.8}
.zerodeck-qam-content{flex:1;min-width:0;overflow:auto;padding:12px}
.zerodeck-qam-content>*{min-width:0}
.zerodeck-qam-heading{margin:0 0 8px;font-size:13px;text-transform:uppercase;letter-spacing:.04em;font-weight:600;opacity:.8}
.zerodeck-qam-footer{padding:8px 12px;border-top:1px solid #2a475e;font-size:12px;opacity:.8}
.zerodeck-qam-error{color:#ffb3b3;margin-bottom:8px}
.zerodeck-qam-actions{display:flex;gap:8px;margin-bottom:8px;align-items:center;flex-wrap:wrap}
.zerodeck-qam-actions button,.zerodeck-qam-header button,.zerodeck-qam-manage button{background:#2a475e;color:#c6d4df;border:0;border-radius:4px;padding:4px 8px;cursor:pointer}
.zerodeck-qam-manage{margin:8px 0;border:1px solid #2a475e;border-radius:4px;padding:6px 8px}
.zerodeck-qam-manage summary{cursor:pointer}
.zerodeck-qam-manage-controls{display:flex;gap:8px;flex-wrap:wrap;margin-top:8px}
.zerodeck-qam-system section{margin-bottom:16px}
.zerodeck-qam-system h3{margin:0 0 8px;font-size:13px;text-transform:uppercase;letter-spacing:.04em;opacity:.8}
.zerodeck-qam-update{margin:0 0 4px;font-weight:600}
.zerodeck-qam-ok{color:#a4d007}
.zerodeck-qam-warn{color:#e5c07b}
.zerodeck-qam-update-error{color:#ffb3b3}
.zerodeck-qam-hint{margin:0 0 8px;opacity:.75;font-size:12px}
.zerodeck-qam-fact{margin:2px 0;font-size:13px}
.zerodeck-qam-command{white-space:pre-wrap;overflow-wrap:anywhere;max-width:100%}
`;

function renderUiRoot(rootClass: string, content: ReactNode): ReactNode {
  return createElement(
    'div',
    { className: rootClass },
    createElement('style', null, QAM_CSS),
    createElement(UiStyles),
    createElement('div', { className: 'zd-ui' }, content),
  );
}

function fact(label: string, value: string): ReactNode {
  return createElement('div', { className: 'zerodeck-qam-fact', key: label }, `${label}: ${value}`);
}

function renderSystem(props: QamViewProps): ReactNode {
  const summary = describeUpdate(props.update, props.now ?? Date.now());
  const installed = props.installed;
  const toneClass =
    summary.tone === 'error' ? 'zerodeck-qam-update-error' : `zerodeck-qam-${summary.tone}`;
  return createElement(
    'div',
    { className: 'zerodeck-qam-system' },
    createElement(SystemPanel, {
      status: props.systemStatus,
      operation: props.systemOperation,
      plan: props.systemPlan,
      planId: props.systemPlanId,
      authorizationCommand: props.systemAuthorization,
      error: props.actionError,
      busy: props.systemBusy,
      onCheck: props.onSystemCheck,
      onPlanUpgrade: props.onSystemPlanUpgrade,
      onApply: props.onSystemApply,
      onCancel: props.onSystemCancel,
      onSwitch: props.onSystemSwitch,
      onRollback: props.onSystemRollback,
      onUninstall: props.onSystemUninstall,
    }),
    createElement(
      'section',
      { 'data-testid': 'zerodeck-updates', 'aria-label': 'Updates' },
      createElement('h3', null, 'Updates'),
      createElement(
        'p',
        {
          className: `zerodeck-qam-update ${toneClass}`,
          'data-testid': 'zerodeck-update-headline',
        },
        summary.headline,
      ),
      createElement('p', { className: 'zerodeck-qam-hint' }, summary.detail),
      fact('Running', installed?.version ?? 'unknown'),
      installed ? fact('Build', installed.build_id) : null,
      createElement(
        'p',
        { className: 'zerodeck-qam-hint' },
        'Privileged actions require external authorization; the panel shows the exact command.',
      ),
    ),
    createElement(DiagnosticsPanel, props),
  );
}

/** Finds a plugin row button by its stable `data-plugin-name` attribute. */
function findPluginRow(panel: HTMLElement, name: string): HTMLElement | null {
  for (const row of panel.querySelectorAll<HTMLElement>('[data-plugin-name]')) {
    if (row.getAttribute('data-plugin-name') !== name) continue;
    return row.querySelector<HTMLElement>('button') ?? row;
  }
  return null;
}

/** Focusable plugin row buttons in rendered order. */
function pluginRowButtons(panel: HTMLElement): HTMLElement[] {
  return [...panel.querySelectorAll<HTMLElement>('[data-plugin-name]')]
    .map((row) => row.querySelector<HTMLElement>('button') ?? row)
    .filter((button): button is HTMLElement => button !== null);
}

function renderTabButton(
  id: string,
  controls: string,
  label: string,
  selected: boolean,
  onClick: () => void,
): ReactNode {
  return createElement(
    'button',
    {
      type: 'button',
      id,
      className: 'zd-button zd-button--secondary',
      role: 'tab',
      'aria-selected': selected,
      'aria-controls': controls,
      onClick,
    },
    label,
  );
}

/**
 * Renders the QAM panel. A closed native tab shows its landing button, while a closed overlay
 * shows the floating toggle. Plugin details and system content are isolated behind error panels.
 */
export function QamView(props: QamViewProps): ReactNode {
  const selected = props.selected
    ? props.plugins.find((plugin) => plugin.name === props.selected)
    : undefined;
  const selectedName = selected?.name;
  const tab: QamTab = props.tab ?? 'plugins';
  const variant: QamVariant = props.variant ?? (props.surface === 'native' ? 'native' : 'overlay');
  const rootClass =
    variant === 'native' ? 'zerodeck-qam-root zerodeck-qam-native' : 'zerodeck-qam-root';
  const panelRef = useRef<HTMLElement | null>(null);
  const previousOpen = useRef(props.open);
  const previousSelected = useRef<string | undefined>(selectedName);
  const previousTab = useRef<QamTab>(tab);
  const previousOrder = useRef<string[]>(props.plugins.map((plugin) => plugin.name));

  useEffect(() => {
    const wasOpen = previousOpen.current;
    const wasSelected = previousSelected.current;
    const previousNames = previousOrder.current;
    const nextNames = props.plugins.map((plugin) => plugin.name);
    previousSelected.current = selectedName;
    previousOrder.current = nextNames;
    if (!props.open || !wasOpen || tab !== 'plugins') return;
    const panel = panelRef.current;
    if (!panel) return;
    const doc = panel.ownerDocument;
    const active = doc.activeElement as HTMLElement | null;
    // Never pull focus away from an unrelated surface; only react when focus was in the panel or
    // was dropped to the document body by the previous view unmounting.
    const focusIsLocal = !active || active === doc.body || panel.contains(active);
    if (!focusIsLocal) return;
    if (wasSelected !== selectedName) {
      if (selectedName !== undefined) {
        focusElement(panel.querySelector<HTMLElement>('[aria-label="Back to plugins"]'));
        return;
      }
      if (wasSelected !== undefined) {
        const sameRow = findPluginRow(panel, wasSelected);
        if (sameRow) {
          focusElement(sameRow);
          return;
        }
        const rows = pluginRowButtons(panel);
        if (rows.length === 0) {
          const empty = panel.querySelector<HTMLElement>('[data-testid="zerodeck-plugin-empty"]');
          focusElement(empty ?? panel.querySelector<HTMLElement>('#zerodeck-plugins-heading'));
          return;
        }
        const oldIndex = previousNames.indexOf(wasSelected);
        const targetIndex = oldIndex >= 0 ? Math.min(oldIndex, rows.length - 1) : rows.length - 1;
        focusElement(rows[targetIndex]);
      }
      return;
    }
    if (previousNames.length > 0 && nextNames.length === 0) {
      const empty = panel.querySelector<HTMLElement>('[data-testid="zerodeck-plugin-empty"]');
      focusElement(empty ?? panel.querySelector<HTMLElement>('#zerodeck-plugins-heading'));
    }
  }, [props.open, props.plugins, selectedName, tab]);

  useEffect(() => {
    const wasOpen = previousOpen.current;
    const wasTab = previousTab.current;
    previousTab.current = tab;
    previousOpen.current = props.open;
    if (!props.open || !wasOpen || wasTab === tab) return;
    const panel = panelRef.current;
    if (!panel) return;
    const doc = panel.ownerDocument;
    const active = doc.activeElement as HTMLElement | null;
    // Explicit tab activation keeps focus on the tab control (Steam spatial navigation uses it).
    if (active && panel.contains(active) && active.getAttribute('role') === 'tab') return;
    const focusIsLocal = !active || active === doc.body || panel.contains(active);
    if (!focusIsLocal) return;
    const tabpanel = panel.querySelector<HTMLElement>(`#zerodeck-tabpanel-${tab}`);
    const heading = tabpanel?.querySelector<HTMLElement>('h2, h3') ?? null;
    focusElement(heading ?? tabpanel);
  }, [props.open, tab]);

  if (!props.open && variant === 'native') {
    return renderUiRoot(
      rootClass,
      createElement(
        'section',
        {
          className: 'zerodeck-qam-native-landing',
          'data-testid': 'zerodeck-qam-native-landing',
          'aria-label': 'ZeroDeck',
        },
        createElement('strong', null, 'ZeroDeck'),
        createElement(Button, { variant: 'primary', onClick: props.onToggleOpen }, 'Open ZeroDeck'),
      ),
    );
  }
  return renderUiRoot(
    rootClass,
    props.open
      ? createElement(
          'section',
          {
            ref: panelRef,
            id: 'zerodeck-qam-panel',
            className: 'zerodeck-qam-panel',
            'data-testid': 'zerodeck-qam-panel',
            role: 'region',
            'aria-label': 'ZeroDeck Quick Access Menu',
            tabIndex: -1,
          },
          createElement(
            'header',
            { className: 'zerodeck-qam-header' },
            createElement('strong', null, 'ZeroDeck'),
            createElement(
              Button,
              {
                variant: 'secondary',
                onClick: props.onToggleOpen,
                'aria-label': 'Close ZeroDeck menu',
              },
              'Close',
            ),
          ),
          createElement(
            'nav',
            { className: 'zerodeck-qam-tabs', role: 'tablist', 'aria-label': 'ZeroDeck areas' },
            renderTabButton(
              'zerodeck-tab-plugins',
              'zerodeck-tabpanel-plugins',
              'Plugins',
              tab === 'plugins',
              () => props.onOpenTab?.('plugins'),
            ),
            renderTabButton(
              'zerodeck-tab-system',
              'zerodeck-tabpanel-system',
              'ZeroDeck',
              tab === 'system',
              () => props.onOpenTab?.('system'),
            ),
          ),
          createElement(
            'div',
            {
              id: `zerodeck-tabpanel-${tab}`,
              className: 'zerodeck-qam-content',
              role: 'tabpanel',
              'aria-labelledby': `zerodeck-tab-${tab}`,
              'aria-label': tab === 'system' ? 'ZeroDeck' : 'Plugins',
              tabIndex: -1,
            },
            tab === 'system'
              ? createElement(
                  PanelBoundary,
                  {
                    resetKey: 'system',
                    label: 'Panel unavailable',
                    testId: 'zerodeck-system-error',
                  },
                  renderSystem(props),
                )
              : createElement(
                  Fragment,
                  null,
                  createElement(
                    'h3',
                    {
                      id: 'zerodeck-plugins-heading',
                      className: 'zerodeck-qam-heading',
                      tabIndex: -1,
                    },
                    'Plugins',
                  ),
                  renderPlugins(props, selected),
                ),
          ),
          props.errors.length > 0
            ? createElement(
                'div',
                { className: 'zerodeck-qam-content', 'data-testid': 'zerodeck-qam-errors' },
                props.errors.map((error) =>
                  createElement(
                    'p',
                    { className: 'zerodeck-qam-error', key: error.name },
                    `${error.name}: ${error.error}`,
                  ),
                ),
              )
            : null,
          createElement(
            'footer',
            { className: 'zerodeck-qam-footer', 'data-testid': 'zerodeck-qam-cef' },
            `ZeroDeck${props.installed?.version ? ` ${props.installed.version}` : ''} · Steam: ${props.cefState}`,
          ),
        )
      : createElement(
          'button',
          {
            type: 'button',
            className: 'zerodeck-qam-toggle',
            'data-testid': 'zerodeck-qam-toggle',
            onClick: props.onToggleOpen,
          },
          'ZeroDeck',
        ),
  );
}
