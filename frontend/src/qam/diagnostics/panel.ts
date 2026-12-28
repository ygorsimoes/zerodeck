/**
 * Read-only diagnostics section for the ZeroDeck tab.
 *
 * Displays daemon, Steam OS/client, CEF, surface, safe-mode and plugin failure facts from validated
 * status input. It performs no I/O, exposes no tokens or paths and never mutates runtime state.
 */

import { createElement, type ReactNode } from 'react';

import type { QamSteamEnvironment, QamViewProps } from '../view.ts';

function fact(label: string, value: string): ReactNode {
  return createElement('div', { className: 'zerodeck-qam-fact', key: label }, `${label}: ${value}`);
}

function describeSteamOs(environment: QamSteamEnvironment | null | undefined): string {
  const release = environment?.os;
  if (!release) return 'not detected';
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
      return 'enabled';
    case 'absent':
      return 'disabled';
    case 'invalid':
      return 'invalid';
    default:
      return 'unknown';
  }
}

function describeSteamClient(environment: QamSteamEnvironment | null | undefined): string {
  if (!environment) return 'not detected';
  const channel = environment.client_channel ?? 'unknown channel';
  const running = environment.client_running ? 'running' : 'stopped';
  return `${channel} · ${running}`;
}

/** Read-only diagnostics shared by the ZeroDeck area and support reports. */
export function DiagnosticsPanel(props: QamViewProps): ReactNode {
  const installed = props.installed;
  const failing = new Set([
    ...props.plugins
      .filter((plugin) => plugin.error || plugin.failureReason)
      .map((plugin) => plugin.name),
    ...props.errors.map((error) => error.name),
  ]);
  return createElement(
    'section',
    { 'data-testid': 'zerodeck-diagnostics', 'aria-label': 'Diagnostics' },
    createElement('h3', null, 'Diagnostics'),
    fact('Daemon', installed ? `connected · v${installed.version}` : 'unavailable'),
    fact('System', describeSteamOs(props.steamEnvironment)),
    fact('Steam client', describeSteamClient(props.steamEnvironment)),
    fact('CEF debugging', describeCefMarker(props.steamEnvironment)),
    fact(
      'Surface',
      props.surface === 'native'
        ? 'Steam Quick Access Menu'
        : props.surface === 'overlay'
          ? 'page overlay'
          : 'unknown',
    ),
    fact(
      'Steam integration',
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
            'This Steam client uses native ES modules; support is under experimental validation.',
          )
        : null,
    fact('Safe mode', installed ? (installed.safe_mode ? 'enabled' : 'disabled') : 'unknown'),
    fact(
      'Python host',
      installed ? (installed.python_host_ready ? 'ready' : 'unavailable') : 'unknown',
    ),
    fact('Plugin failures', String(failing.size)),
  );
}
