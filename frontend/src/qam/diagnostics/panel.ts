import { createElement, type ReactNode } from 'react';

import type { QamSteamEnvironment, QamViewProps } from '../view.ts';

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
  );
}
