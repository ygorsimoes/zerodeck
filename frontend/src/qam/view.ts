import { Component, createElement, type ReactNode } from 'react';

import type { QamSurface } from './native.ts';

/** Render variant: the native tab has no page overlay positioning or floating toggle. */
export type QamVariant = 'native' | 'overlay';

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

export interface QamHealthEntry {
  name: string;
  state: string;
  pid?: number | null;
  rss_bytes?: number | null;
  cpu_seconds?: number | null;
}

export interface QamAvailableUpdate {
  version: string;
  digest: string;
  channel: string;
}

export interface QamUpdateStatus {
  outcome: 'available' | 'up_to_date' | 'failed' | 'never' | 'unreadable';
  checked_at?: number;
  channel?: string;
  valid_until?: number | null;
  available?: QamAvailableUpdate | null;
  failure?: string | null;
}

export interface QamInstalledInfo {
  version: string;
  build_id: string;
  safe_mode: boolean;
  python_host_ready: boolean;
}

/** SteamOS data read from `os-release` by the daemon. */
export interface QamSteamOsRelease {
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

export type UpdateTone = 'ok' | 'warn' | 'error';

export interface UpdateSummary {
  headline: string;
  detail: string;
  tone: UpdateTone;
}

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
  /** Milliseconds used to judge whether a check expired; tests pin it, the app passes `Date.now()`. */
  now?: number;
  onToggleOpen: () => void;
  onOpenTab?: (tab: QamTab) => void;
  onSelect: (name: string) => void;
  /** Returns from a plugin's detail to the list. */
  onBack?: () => void;
  onTogglePlugin: (plugin: QamPluginEntry) => void;
  onReload: (name: string) => void;
  /** Moves a plugin in `pluginOrder`; omitted when ordering is unavailable. */
  onMove?: (name: string, direction: -1 | 1) => void;
}

/** Formats a worker sample for the panel; `null` when the platform exposes no metrics. */
export function formatHealth(entry: QamHealthEntry | undefined): string | null {
  if (!entry) return null;
  const parts: string[] = [];
  if (typeof entry.rss_bytes === 'number') {
    parts.push(`${Math.round(entry.rss_bytes / (1024 * 1024))} MB`);
  }
  if (typeof entry.cpu_seconds === 'number') {
    parts.push(`${entry.cpu_seconds.toFixed(1)}s CPU`);
  }
  return parts.length > 0 ? parts.join(' · ') : null;
}

/** Stable UTC rendering: the panel never guesses the Deck's timezone. */
export function formatCheckedAt(seconds: number | undefined | null): string | null {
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
      return 'canal inacessível';
    case 'rejected':
      return 'resposta rejeitada';
    case 'expired':
      return 'autorização vencida';
    case 'invalid':
      return 'estado local inválido';
    default:
      return 'falha desconhecida';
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
      return `O resultado está vencido; ${action} antes de instalar.`;
    case 'unknown':
      return `A validade desta consulta não está registrada; ${action} antes de instalar.`;
    case 'clock':
      return `O relógio do dispositivo está antes desta verificação; ${action} para obter um resultado confiável.`;
    default:
      return '';
  }
}

/**
 * Describes the last signed check. A missing, unreadable or expired check is never rendered as
 * "up to date": the installed generation is only claimed current while the authorization holds.
 */
export function describeUpdate(
  update: QamUpdateStatus | null | undefined,
  nowMs: number,
): UpdateSummary {
  if (!update) {
    return {
      headline: 'Status de atualização indisponível',
      detail:
        'O daemon não respondeu à consulta de atualização. Os plugins continuam disponíveis; tente reabrir o painel.',
      tone: 'warn',
    };
  }
  const checked = formatCheckedAt(update.checked_at);
  const validity = checkValidity(update, nowMs);
  switch (update.outcome) {
    case 'available': {
      const release = update.available;
      const channel = release?.channel ?? update.channel ?? 'desconhecido';
      return {
        headline: release
          ? `Versão ${release.version} disponível no canal ${channel}`
          : 'Atualização disponível',
        detail:
          `Verificado em ${checked ?? 'data desconhecida'}. Para instalar, use o zerodeckctl no modo Desktop. ${validityHint(validity, 'Rode `zerodeckctl update --check-only` novamente')}`.trim(),
        tone: validity === 'valid' ? 'ok' : 'warn',
      };
    }
    case 'up_to_date':
      if (validity !== 'valid') {
        return {
          headline: 'Não é possível confirmar que a versão está atualizada',
          detail:
            `Verificada em ${checked ?? 'data desconhecida'}, mas ${validityHint(validity, 'Rode `zerodeckctl update --check-only` novamente')}`.trim(),
          tone: 'warn',
        };
      }
      return {
        headline: `Você está na versão mais recente do canal ${update.channel ?? 'desconhecido'}`,
        detail: `Verificado em ${checked ?? 'data desconhecida'}.`,
        tone: 'ok',
      };
    case 'failed':
      return {
        headline: `A última verificação falhou (${describeFailure(update.failure)})`,
        detail: `Tentativa em ${checked ?? 'data desconhecida'}. Rode \`zerodeckctl update --check-only\` para registrar um resultado novo.`,
        tone: 'error',
      };
    case 'unreadable':
      return {
        headline: 'Não foi possível ler a última verificação',
        detail:
          'O arquivo de estado da atualização não pôde ser usado (ausente, sem permissão ou incompatível). Rode `zerodeckctl update --check-only` novamente.',
        tone: 'warn',
      };
    default:
      return {
        headline: 'Nenhuma verificação registrada',
        detail:
          'Este ZeroDeck ainda não registrou uma verificação de atualização. A verificação automática não é habilitada por padrão; rode `zerodeckctl update --check-only` no modo Desktop.',
        tone: 'warn',
      };
  }
}

interface BoundaryState {
  error: Error | null;
}

/** Isolates a subtree that throws while rendering so the rest of the panel stays alive. */
class PanelBoundary extends Component<
  { resetKey: string; label: string; testId: string; children?: ReactNode },
  BoundaryState
> {
  state: BoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): BoundaryState {
    return { error };
  }

  componentDidUpdate(previous: { resetKey: string }): void {
    if (previous.resetKey !== this.props.resetKey && this.state.error) {
      this.setState({ error: null });
    }
  }

  render(): ReactNode {
    if (this.state.error) {
      return createElement(
        'p',
        { className: 'zerodeck-qam-error', 'data-testid': this.props.testId },
        `${this.props.label}: ${this.state.error.message}`,
      );
    }
    return this.props.children;
  }
}

const QAM_CSS = `
.zerodeck-qam-toggle{position:fixed;right:16px;bottom:16px;z-index:10002;background:#1a9fff;color:#fff;border:0;border-radius:16px;padding:8px 14px;font:inherit;cursor:pointer}
.zerodeck-qam-panel{position:fixed;right:0;top:0;bottom:0;width:360px;z-index:10001;background:#1b2838;color:#c6d4df;box-shadow:-4px 0 12px rgba(0,0,0,.5);display:flex;flex-direction:column;font:14px/1.35 sans-serif}
.zerodeck-qam-native .zerodeck-qam-panel{position:static;width:100%;height:100%;box-shadow:none}
.zerodeck-qam-panel :focus-visible{outline:2px solid #66c0f4;outline-offset:2px}
.zerodeck-qam-header{display:flex;align-items:center;justify-content:space-between;padding:12px;border-bottom:1px solid #2a475e}
.zerodeck-qam-tabs{display:flex;gap:8px;padding:8px 12px;border-bottom:1px solid #2a475e}
.zerodeck-qam-tabs button{flex:1;background:#2a475e;color:#c6d4df;border:0;border-radius:4px;padding:6px 8px;cursor:pointer}
.zerodeck-qam-tabs button[aria-selected="true"]{background:#1a9fff;color:#fff}
.zerodeck-qam-plugin-list{list-style:none;margin:0;padding:0;display:flex;flex-direction:column;gap:4px}
.zerodeck-qam-plugin-list button{display:flex;align-items:center;justify-content:space-between;gap:8px;width:100%;background:#2a475e;color:#c6d4df;border:0;border-radius:4px;padding:8px;cursor:pointer;text-align:left}
.zerodeck-qam-plugin-list button:hover{background:#35566f}
.zerodeck-qam-plugin-state{font-size:12px;opacity:.8}
.zerodeck-qam-content{flex:1;overflow:auto;padding:12px}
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
`;

function fact(label: string, value: string): ReactNode {
  return createElement('div', { className: 'zerodeck-qam-fact', key: label }, `${label}: ${value}`);
}

function describeSteamOs(environment: QamSteamEnvironment | null | undefined): string {
  const release = environment?.os;
  if (!release) return 'não detectado';
  const name = release.id === 'steamos' ? 'SteamOS' : release.id;
  if (release.version_id && release.build_id)
    return `${name} ${release.version_id} (${release.build_id})`;
  if (release.version_id) return `${name} ${release.version_id}`;
  if (release.build_id) return `${name} build ${release.build_id}`;
  return name;
}

function describeCefMarker(environment: QamSteamEnvironment | null | undefined): string {
  switch (environment?.cef_marker) {
    case 'present':
      return 'ativada';
    case 'absent':
      return 'desativada';
    case 'invalid':
      return 'inválida';
    default:
      return 'desconhecida';
  }
}

function describeSteamClient(environment: QamSteamEnvironment | null | undefined): string {
  if (!environment) return 'não detectado';
  const channel = environment.client_channel ?? 'canal desconhecido';
  const running = environment.client_running ? 'em execução' : 'parado';
  return `${channel} · ${running}`;
}

function renderPlugins(props: QamViewProps, selected: QamPluginEntry | undefined): ReactNode {
  if (!selected) {
    return createElement(
      'div',
      { className: 'zerodeck-qam-plugins' },
      props.plugins.length > 0
        ? createElement(
            'ul',
            { className: 'zerodeck-qam-plugin-list', 'data-testid': 'zerodeck-plugin-list' },
            props.plugins.map((plugin) =>
              createElement(
                'li',
                { key: plugin.name },
                createElement(
                  'button',
                  {
                    type: 'button',
                    onClick: () => props.onSelect(plugin.name),
                    'aria-label': `Open ${plugin.name}, ${plugin.disabled ? 'Desativado' : plugin.state}`,
                  },
                  createElement('span', null, plugin.name),
                  createElement(
                    'span',
                    { className: 'zerodeck-qam-plugin-state' },
                    plugin.disabled ? 'Desativado' : plugin.state,
                  ),
                ),
              ),
            ),
          )
        : createElement('p', null, 'No plugins installed.'),
    );
  }

  const health = formatHealth(props.health?.[selected.name]);
  const index = props.plugins.findIndex((plugin) => plugin.name === selected.name);
  const atStart = index <= 0;
  const atEnd = index < 0 || index === props.plugins.length - 1;
  return createElement(
    'article',
    { 'data-testid': 'zerodeck-qam-plugin' },
    createElement(
      'div',
      { className: 'zerodeck-qam-actions' },
      createElement(
        'button',
        { type: 'button', 'aria-label': 'Back to plugins', onClick: () => props.onBack?.() },
        '←',
      ),
      createElement('strong', null, selected.name),
      createElement(
        'span',
        { style: { opacity: 0.7 } },
        `${selected.version ?? 'unknown'} · ${selected.state}`,
      ),
      health
        ? createElement(
            'span',
            { 'data-testid': 'zerodeck-plugin-health', style: { opacity: 0.7 } },
            ` · ${health}`,
          )
        : null,
    ),
    createElement(
      'details',
      { className: 'zerodeck-qam-manage' },
      createElement('summary', null, 'Gerenciar'),
      createElement(
        'div',
        { className: 'zerodeck-qam-manage-controls' },
        props.onMove
          ? createElement(
              'button',
              {
                type: 'button',
                'aria-label': `Move ${selected.name} up`,
                disabled: props.busy === selected.name || atStart,
                onClick: () => props.onMove?.(selected.name, -1),
              },
              '↑',
            )
          : null,
        props.onMove
          ? createElement(
              'button',
              {
                type: 'button',
                'aria-label': `Move ${selected.name} down`,
                disabled: props.busy === selected.name || atEnd,
                onClick: () => props.onMove?.(selected.name, 1),
              },
              '↓',
            )
          : null,
        createElement(
          'button',
          {
            type: 'button',
            disabled: props.busy === selected.name,
            onClick: () => props.onTogglePlugin(selected),
          },
          selected.disabled ? 'Enable' : 'Disable',
        ),
        createElement(
          'button',
          {
            type: 'button',
            disabled: props.busy === selected.name,
            onClick: () => props.onReload(selected.name),
          },
          props.busy === selected.name ? 'Working…' : 'Reload',
        ),
      ),
    ),
    props.actionError
      ? createElement(
          'p',
          { className: 'zerodeck-qam-error', 'data-testid': 'zerodeck-action-error' },
          `${props.actionError.name}: ${props.actionError.message}`,
        )
      : null,
    selected.failureReason
      ? createElement(
          'p',
          { className: 'zerodeck-qam-error', 'data-testid': 'zerodeck-plugin-backend-error' },
          `Backend failed: ${selected.failureReason}`,
        )
      : null,
    selected.error
      ? createElement(
          'p',
          { className: 'zerodeck-qam-error', 'data-testid': 'zerodeck-plugin-error' },
          `Frontend failed: ${selected.error}`,
        )
      : selected.disabled
        ? createElement('p', null, 'This plugin is disabled.')
        : createElement(
            PanelBoundary,
            {
              resetKey: `${selected.name}:${selected.version}:${selected.state}`,
              label: 'Frontend failed',
              testId: 'zerodeck-plugin-render-error',
            },
            selected.content ?? createElement('p', null, 'This plugin has no panel.'),
          ),
  );
}

function renderSystem(props: QamViewProps): ReactNode {
  const summary = describeUpdate(props.update, props.now ?? Date.now());
  const installed = props.installed;
  const failing = new Set([
    ...props.plugins
      .filter((plugin) => plugin.error || plugin.failureReason)
      .map((plugin) => plugin.name),
    ...props.errors.map((error) => error.name),
  ]);
  const toneClass =
    summary.tone === 'error' ? 'zerodeck-qam-update-error' : `zerodeck-qam-${summary.tone}`;
  return createElement(
    'div',
    { className: 'zerodeck-qam-system' },
    createElement(
      'section',
      { 'data-testid': 'zerodeck-updates', 'aria-label': 'Atualizações' },
      createElement('h3', null, 'Atualizações'),
      createElement(
        'p',
        {
          className: `zerodeck-qam-update ${toneClass}`,
          'data-testid': 'zerodeck-update-headline',
        },
        summary.headline,
      ),
      createElement('p', { className: 'zerodeck-qam-hint' }, summary.detail),
      fact('Em execução', installed?.version ?? 'desconhecida'),
      installed ? fact('Build', installed.build_id) : null,
      createElement(
        'p',
        { className: 'zerodeck-qam-hint' },
        'Instalar, trocar de canal e fazer rollback continuam no zerodeckctl.',
      ),
    ),
    createElement(
      'section',
      { 'data-testid': 'zerodeck-diagnostics', 'aria-label': 'Diagnóstico' },
      createElement('h3', null, 'Diagnóstico'),
      fact('Daemon', installed ? `conectado · v${installed.version}` : 'indisponível'),
      fact('Sistema', describeSteamOs(props.steamEnvironment)),
      fact('Cliente Steam', describeSteamClient(props.steamEnvironment)),
      fact('Depuração CEF', describeCefMarker(props.steamEnvironment)),
      fact(
        'Superfície',
        props.surface === 'native'
          ? 'menu rápido da Steam'
          : props.surface === 'overlay'
            ? 'sobreposição na página'
            : 'desconhecida',
      ),
      fact(
        'Integração Steam',
        props.steamStrategy && props.steamStrategy !== 'unknown'
          ? `${props.cefState} · ${props.steamStrategy}`
          : props.cefState,
      ),
      props.steamBootstrapError
        ? createElement('p', { className: 'zerodeck-qam-error' }, props.steamBootstrapError)
        : props.steamStrategy === 'esm'
          ? createElement(
              'p',
              { className: 'zerodeck-qam-hint' },
              'Este cliente Steam usa ES modules nativos; suporte em validação experimental.',
            )
          : null,
      fact(
        'Modo seguro',
        installed ? (installed.safe_mode ? 'ativado' : 'desativado') : 'desconhecido',
      ),
      fact(
        'Host Python',
        installed ? (installed.python_host_ready ? 'pronto' : 'indisponível') : 'desconhecido',
      ),
      fact('Falhas de plugin', String(failing.size)),
    ),
  );
}

export function QamView(props: QamViewProps): ReactNode {
  const selected = props.selected
    ? props.plugins.find((plugin) => plugin.name === props.selected)
    : undefined;
  const tab: QamTab = props.tab ?? 'plugins';
  const variant: QamVariant = props.variant ?? (props.surface === 'native' ? 'native' : 'overlay');
  const rootClass =
    variant === 'native' ? 'zerodeck-qam-root zerodeck-qam-native' : 'zerodeck-qam-root';
  if (!props.open && variant === 'native') {
    return createElement('div', { className: rootClass }, createElement('style', null, QAM_CSS));
  }
  return createElement(
    'div',
    { className: rootClass },
    createElement('style', null, QAM_CSS),
    props.open
      ? createElement(
          'section',
          {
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
              'button',
              { type: 'button', onClick: props.onToggleOpen, 'aria-label': 'Close ZeroDeck menu' },
              'Close',
            ),
          ),
          createElement(
            'nav',
            { className: 'zerodeck-qam-tabs', role: 'tablist', 'aria-label': 'ZeroDeck areas' },
            createElement(
              'button',
              {
                type: 'button',
                role: 'tab',
                'aria-selected': tab === 'plugins',
                onClick: () => props.onOpenTab?.('plugins'),
              },
              'Plugins',
            ),
            createElement(
              'button',
              {
                type: 'button',
                role: 'tab',
                'aria-selected': tab === 'system',
                onClick: () => props.onOpenTab?.('system'),
              },
              'ZeroDeck',
            ),
          ),
          createElement(
            'div',
            {
              className: 'zerodeck-qam-content',
              role: 'tabpanel',
              'aria-label': tab === 'system' ? 'ZeroDeck' : 'Plugins',
            },
            tab === 'system'
              ? createElement(
                  PanelBoundary,
                  {
                    resetKey: 'system',
                    label: 'Painel indisponível',
                    testId: 'zerodeck-system-error',
                  },
                  renderSystem(props),
                )
              : renderPlugins(props, selected),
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
