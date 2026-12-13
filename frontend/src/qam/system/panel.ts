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
  onCancel?: () => void;
  onUninstall?: () => void;
}

function fact(label: string, value: string): ReactNode {
  return createElement('div', { className: 'zerodeck-qam-fact', key: label }, `${label}: ${value}`);
}

function operationText(operation: AdminOperation | null | undefined): string | null {
  if (!operation) return null;
  if (operation.phase === 'downloading' && typeof operation.progress === 'number') {
    return `${operation.phase} · ${operation.progress}%`;
  }
  return operation.phase;
}

/** ZeroDeck lifecycle panel. Every privileged action still requires an external approval. */
export function SystemPanel(props: SystemPanelProps): ReactNode {
  const status = props.status;
  const operation = props.operation ?? status?.operation;
  const available =
    status !== undefined && status !== null && status.admin_authorization !== 'unavailable';
  const plan = props.planId;
  return createElement(
    'div',
    { className: 'zerodeck-qam-system', 'data-testid': 'zerodeck-system-panel' },
    createElement('h3', null, 'ZeroDeck'),
    fact('Em execução', status?.installed?.version ?? 'desconhecida'),
    fact('Canal selecionado', status?.selected_channel ?? 'desconhecido'),
    fact('Versão disponível', status?.available?.version ?? 'nenhuma'),
    fact('Rollback disponível', status?.rollback_available ? 'sim' : 'não'),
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
      available
        ? createElement(
            'button',
            { type: 'button', disabled: props.busy, onClick: () => props.onPlanUpgrade?.() },
            'Preparar atualização',
          )
        : null,
      plan
        ? createElement(
            'button',
            { type: 'button', disabled: props.busy, onClick: () => props.onApply?.() },
            'Aplicar plano',
          )
        : null,
      plan
        ? createElement(
            'button',
            { type: 'button', disabled: props.busy, onClick: () => props.onCancel?.() },
            'Cancelar plano',
          )
        : null,
      available
        ? createElement(
            'button',
            { type: 'button', disabled: props.busy, onClick: () => props.onUninstall?.() },
            'Desinstalar',
          )
        : null,
    ),
    plan
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint', 'data-testid': 'zerodeck-plan' },
          `Plano: ${plan}`,
        )
      : null,
    status?.admin_authorization === 'cli-only'
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint' },
          'Autorize no Desktop Mode com `sudo zerodeckctl admin authorize --plan <id> --root /home/.zerodeck`; depois volte ao painel e aplique o plano.',
        )
      : null,
    status?.admin_authorization === 'polkit'
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint' },
          'Autorize com `pkexec /home/.zerodeck/bin/zerodeck-authorize admin authorize --plan <id>`; depois volte ao painel e aplique o plano.',
        )
      : null,
    status?.admin_authorization === 'unavailable'
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint' },
          'Nenhum mecanismo de autorização está instalado. Use o zerodeckctl no Desktop Mode.',
        )
      : null,
  );
}
