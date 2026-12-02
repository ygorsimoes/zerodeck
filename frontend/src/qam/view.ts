import { Component, createElement, type ReactNode } from 'react';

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

export interface QamViewProps {
  open: boolean;
  plugins: QamPluginEntry[];
  selected?: string;
  errors: Array<{ name: string; error: string }>;
  cefState: string;
  busy?: string;
  /** Last action failure for the selected plugin, shown instead of only in the console. */
  actionError?: { name: string; message: string } | null;
  /** Per-plugin worker resources from `zerodeck/health`. */
  health?: Record<string, QamHealthEntry>;
  onToggleOpen: () => void;
  onSelect: (name: string) => void;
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

interface BoundaryState {
  error: Error | null;
}

/** Isolates a plugin that throws while rendering so its neighbours and the panel stay alive. */
class PluginBoundary extends Component<{ resetKey: string; children?: ReactNode }, BoundaryState> {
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
        { className: 'zerodeck-qam-error', 'data-testid': 'zerodeck-plugin-render-error' },
        `Frontend failed: ${this.state.error.message}`,
      );
    }
    return this.props.children;
  }
}

const QAM_CSS = `
.zerodeck-qam-toggle{position:fixed;right:16px;bottom:16px;z-index:10002;background:#1a9fff;color:#fff;border:0;border-radius:16px;padding:8px 14px;font:inherit;cursor:pointer}
.zerodeck-qam-panel{position:fixed;right:0;top:0;bottom:0;width:360px;z-index:10001;background:#1b2838;color:#c6d4df;box-shadow:-4px 0 12px rgba(0,0,0,.5);display:flex;flex-direction:column;font:14px/1.35 sans-serif}
.zerodeck-qam-header{display:flex;align-items:center;justify-content:space-between;padding:12px;border-bottom:1px solid #2a475e}
.zerodeck-qam-list{display:flex;gap:4px;overflow-x:auto;padding:8px 12px;border-bottom:1px solid #2a475e}
.zerodeck-qam-list button{background:#2a475e;color:#c6d4df;border:0;border-radius:4px;padding:6px 8px;cursor:pointer;white-space:nowrap}
.zerodeck-qam-list button[aria-pressed="true"]{background:#1a9fff;color:#fff}
.zerodeck-qam-content{flex:1;overflow:auto;padding:12px}
.zerodeck-qam-footer{padding:8px 12px;border-top:1px solid #2a475e;font-size:12px;opacity:.8}
.zerodeck-qam-error{color:#ffb3b3;margin-bottom:8px}
.zerodeck-qam-actions{display:flex;gap:8px;margin-bottom:8px}
.zerodeck-qam-actions button,.zerodeck-qam-header button{background:#2a475e;color:#c6d4df;border:0;border-radius:4px;padding:4px 8px;cursor:pointer}
`;

export function QamView(props: QamViewProps): ReactNode {
  const selected =
    props.plugins.find((plugin) => plugin.name === props.selected) ?? props.plugins[0];
  const health = selected ? formatHealth(props.health?.[selected.name]) : null;
  return createElement(
    'div',
    { className: 'zerodeck-qam-root' },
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
            { className: 'zerodeck-qam-list', 'aria-label': 'Plugins' },
            props.plugins.map((plugin) =>
              createElement(
                'button',
                {
                  type: 'button',
                  key: plugin.name,
                  'aria-pressed': selected?.name === plugin.name,
                  onClick: () => props.onSelect(plugin.name),
                },
                plugin.name,
              ),
            ),
          ),
          createElement(
            'div',
            { className: 'zerodeck-qam-content' },
            selected
              ? createElement(
                  'article',
                  { 'data-testid': 'zerodeck-qam-plugin' },
                  createElement(
                    'div',
                    { className: 'zerodeck-qam-actions' },
                    props.onMove
                      ? createElement(
                          'button',
                          {
                            type: 'button',
                            'aria-label': `Move ${selected.name} up`,
                            disabled: props.busy === selected.name,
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
                            disabled: props.busy === selected.name,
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
                  props.actionError
                    ? createElement(
                        'p',
                        {
                          className: 'zerodeck-qam-error',
                          'data-testid': 'zerodeck-action-error',
                        },
                        `${props.actionError.name}: ${props.actionError.message}`,
                      )
                    : null,
                  selected.failureReason
                    ? createElement(
                        'p',
                        {
                          className: 'zerodeck-qam-error',
                          'data-testid': 'zerodeck-plugin-backend-error',
                        },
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
                          PluginBoundary,
                          { resetKey: `${selected.name}:${selected.version}:${selected.state}` },
                          selected.content ?? createElement('p', null, 'This plugin has no panel.'),
                        ),
                )
              : createElement('p', null, 'No plugins installed.'),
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
            `Steam integration: ${props.cefState}`,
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
