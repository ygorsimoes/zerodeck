/**
 * Plugin detail view inside the QAM: identity, health, management actions, error lines and the
 * plugin's own panel content isolated behind an error boundary.
 */

import { createElement, type ReactNode } from 'react';

import { Button } from '../../ui/index.ts';
import { PanelBoundary } from '../boundary.ts';
import type { QamHealthEntry, QamPluginEntry, QamViewProps } from '../view.ts';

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

/**
 * Renders one selected plugin's detail pane. Frontend load failures or a disabled plugin replace
 * the plugin content; backend failures show an error paragraph above it.
 */
export function renderPluginDetails(props: QamViewProps, selected: QamPluginEntry): ReactNode {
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
        Button,
        {
          variant: 'secondary',
          iconOnly: true,
          'aria-label': 'Back to plugins',
          onClick: () => props.onBack?.(),
        },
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
      createElement('summary', null, 'Manage'),
      createElement(
        'div',
        { className: 'zerodeck-qam-manage-controls' },
        props.onMove
          ? createElement(
              Button,
              {
                variant: 'secondary',
                iconOnly: true,
                'aria-label': `Move ${selected.name} up`,
                disabled: props.busy === selected.name || atStart,
                onClick: () => props.onMove?.(selected.name, -1),
              },
              '↑',
            )
          : null,
        props.onMove
          ? createElement(
              Button,
              {
                variant: 'secondary',
                iconOnly: true,
                'aria-label': `Move ${selected.name} down`,
                disabled: props.busy === selected.name || atEnd,
                onClick: () => props.onMove?.(selected.name, 1),
              },
              '↓',
            )
          : null,
        createElement(
          Button,
          {
            variant: 'secondary',
            disabled: props.busy === selected.name,
            onClick: () => props.onTogglePlugin(selected),
          },
          selected.disabled ? 'Enable' : 'Disable',
        ),
        createElement(
          Button,
          {
            variant: 'secondary',
            busy: props.busy === selected.name,
            onClick: () => props.onReload(selected.name),
          },
          props.busy === selected.name ? 'Working…' : 'Reload',
        ),
        props.onUninstall
          ? createElement(
              Button,
              {
                variant: 'danger',
                'data-testid': 'zerodeck-uninstall-plugin',
                disabled: props.busy === selected.name,
                onClick: () => props.onUninstall?.(selected.name),
              },
              'Uninstall',
            )
          : null,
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
