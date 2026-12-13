import { createElement, type ReactNode } from 'react';

import type { AdminOperation, SystemStatus } from './types.ts';

export interface SystemPanelProps {
  status?: SystemStatus | null;
  operation?: AdminOperation | null;
  planId?: string | null;
  busy?: boolean;
  onCheck?: () => void;
  onPlanUpgrade?: () => void;
  onApply?: () => void;
  onUninstall?: () => void;
}

function fact(label: string, value: string): ReactNode {
  return createElement('div', { className: 'zerodeck-qam-fact', key: label }, `${label}: ${value}`);
}

function operationText(operation: AdminOperation | null | undefined): string | null {
  if (!operation) return null;
  if (operation.phase === 'downloading' && operation.progress !== null) {
    return `${operation.phase} · ${operation.progress}%`;
  }
  return operation.phase;
}

/** ZeroDeck lifecycle panel. Privileged buttons are hidden when the backend is CLI-only. */
export function SystemPanel(props: SystemPanelProps): ReactNode {
  const status = props.status;
  const operation = props.operation ?? status?.operation;
  const privileged = status?.admin_authorization === 'polkit';
  return createElement(
    'div',
    { className: 'zerodeck-qam-system', 'data-testid': 'zerodeck-system-panel' },
    createElement('h3', null, 'ZeroDeck'),
    fact('Em execução', status?.installed?.version ?? 'desconhecida'),
    fact('Canal selecionado', status?.selected_channel ?? 'desconhecido'),
    fact('Versão disponível', status?.available?.version ?? 'nenhuma'),
    fact(
      'Autorização',
      status?.admin_authorization === 'polkit'
        ? 'Polkit'
        : status?.admin_authorization === 'cli-only'
          ? 'Desktop Mode'
          : 'indisponível',
    ),
    operation
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint', 'data-testid': 'zerodeck-operation' },
          `Operação: ${operationText(operation)}`,
        )
      : null,
    createElement(
      'div',
      { className: 'zerodeck-qam-actions' },
      createElement(
        'button',
        { type: 'button', disabled: props.busy, onClick: () => props.onCheck?.() },
        props.busy ? 'Working…' : 'Verificar atualizações',
      ),
      privileged
        ? createElement(
            'button',
            { type: 'button', disabled: props.busy, onClick: () => props.onPlanUpgrade?.() },
            'Preparar atualização',
          )
        : null,
      privileged
        ? createElement(
            'button',
            { type: 'button', disabled: props.busy, onClick: () => props.onApply?.() },
            'Aplicar plano',
          )
        : null,
      privileged
        ? createElement(
            'button',
            { type: 'button', disabled: props.busy, onClick: () => props.onUninstall?.() },
            'Desinstalar',
          )
        : null,
    ),
    !privileged
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint' },
          `Operações privilegiadas estão disponíveis no Desktop Mode. Use \`zerodeckctl admin apply --plan ${props.planId ?? '<id>'}\` após autorizar o plano.`,
        )
      : null,
  );
}
