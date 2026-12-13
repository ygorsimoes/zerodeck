import { createElement, type ReactNode, useState } from 'react';

import type {
  AdminAction,
  AdminOperation,
  AdminPlan,
  ReleaseTarget,
  SystemStatus,
} from './types.ts';

export interface SystemPanelProps {
  status?: SystemStatus | null;
  operation?: AdminOperation | null;
  plan?: AdminPlan | null;
  planId?: string | null;
  authorizationCommand?: string | null;
  error?: { name: string; message: string } | null;
  busy?: boolean;
  onCheck?: () => void;
  onPlanUpgrade?: () => void;
  onApply?: () => void;
  onCancel?: () => void;
  onSwitch?: (target: ReleaseTarget) => void;
  onRollback?: () => void;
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

function actionText(action: AdminAction | undefined): string {
  if (!action) return 'desconhecida';
  switch (action.kind) {
    case 'check_updates':
      return 'Verificar atualizações';
    case 'upgrade':
      return 'Atualizar canal';
    case 'switch':
      switch (action.target.kind) {
        case 'stable':
          return 'Mudar para Stable';
        case 'beta':
          return 'Mudar para Beta';
        case 'exact_version':
          return `Instalar versão ${action.target.version}`;
        case 'preview':
          return `Preview PR #${action.target.pr}${action.target.full ? ' (Full)' : ''}`;
      }
      break;
    case 'rollback':
      return 'Rollback';
    case 'uninstall':
      return 'Desinstalar';
  }
  return 'desconhecida';
}

function planDetails(plan: AdminPlan): ReactNode {
  const target = plan.target;
  const from = plan.from;
  const preview = target?.preview;
  return createElement(
    'details',
    { className: 'zerodeck-qam-manage', 'data-testid': 'zerodeck-plan-details' },
    createElement('summary', null, 'Detalhes do plano'),
    fact('Ação', actionText(plan.action)),
    fact('Origem', from ? `${from.version} (${from.build_id})` : 'sem geração confirmada'),
    fact('Destino', target?.version ?? 'rollback / remoção'),
    target?.channel ? fact('Canal de destino', target.channel) : null,
    target?.digest ? fact('Digest gerenciado', target.digest) : null,
    target?.host_digest ? fact('Digest do host', target.host_digest) : null,
    preview ? fact('Preview', `PR #${preview.pr} · ${preview.commit} · ${preview.scope}`) : null,
    plan.source_generation ? fact('Geração de origem', plan.source_generation) : null,
    plan.source_anchor ? fact('Âncora de retorno', plan.source_anchor) : null,
    fact('Expira em', new Date(plan.expires_at * 1000).toISOString()),
    fact(
      'Autorização externa',
      plan.authorized_at
        ? `registrada em ${new Date(plan.authorized_at * 1000).toISOString()}`
        : 'pendente',
    ),
  );
}

/** ZeroDeck lifecycle panel. Every privileged action still requires an external approval. */
export function SystemPanel(props: SystemPanelProps): ReactNode {
  const status = props.status;
  const operation = props.operation ?? status?.operation;
  const plan = props.plan ?? status?.pending_plan ?? null;
  const planId = props.planId ?? plan?.id;
  const available =
    status !== undefined && status !== null && status.admin_authorization !== 'unavailable';
  const [exactVersion, setExactVersion] = useState('');
  const [previewPr, setPreviewPr] = useState('');
  const [previewFull, setPreviewFull] = useState(false);
  const operationActive =
    operation !== null &&
    operation !== undefined &&
    ['checking', 'downloading', 'verifying', 'applying', 'reconnecting'].includes(operation.phase);
  const disabled = props.busy || operationActive;

  const switchTarget = (target: ReleaseTarget) => props.onSwitch?.(target);
  const exactTarget = (): void => {
    const version = exactVersion.trim();
    if (!version) return;
    switchTarget({ kind: 'exact_version', version });
  };
  const previewTarget = (): void => {
    const raw = previewPr.trim();
    if (!/^[0-9]+$/.test(raw)) return;
    const pr = Number(raw);
    if (!Number.isSafeInteger(pr) || pr <= 0) return;
    switchTarget({ kind: 'preview', pr, full: previewFull });
  };

  return createElement(
    'div',
    { className: 'zerodeck-qam-system', 'data-testid': 'zerodeck-system-panel' },
    createElement('h3', null, 'ZeroDeck'),
    fact('Em execução', status?.installed?.version ?? 'desconhecida'),
    fact('Build', status?.installed?.build_id ?? 'desconhecido'),
    fact('Canal selecionado', status?.selected_channel ?? 'desconhecido'),
    fact('Versão disponível', status?.available?.version ?? 'nenhuma'),
    fact('Rollback disponível', status?.rollback_available ? 'sim' : 'não'),
    status?.preview
      ? fact('Preview ativo', `PR #${status.preview.pr} · ${status.preview.scope}`)
      : null,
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
          `Operação: ${operationText(operation)}${operation.error ? ` · ${operation.error}` : ''}`,
        )
      : null,
    plan ? planDetails(plan) : null,
    props.error
      ? createElement(
          'p',
          {
            className: 'zerodeck-qam-update-error',
            'data-testid': 'zerodeck-system-error',
          },
          `${props.error.name}: ${props.error.message}`,
        )
      : null,
    props.authorizationCommand
      ? createElement(
          'pre',
          { className: 'zerodeck-qam-command', 'data-testid': 'zerodeck-authorization-command' },
          props.authorizationCommand,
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
            {
              type: 'button',
              disabled: disabled || status?.pinned,
              onClick: () => props.onPlanUpgrade?.(),
            },
            'Atualizar canal',
          )
        : null,
      available
        ? createElement(
            'button',
            {
              type: 'button',
              disabled: props.busy,
              onClick: () => switchTarget({ kind: 'stable' }),
            },
            'Stable',
          )
        : null,
      available
        ? createElement(
            'button',
            { type: 'button', disabled, onClick: () => switchTarget({ kind: 'beta' }) },
            'Beta',
          )
        : null,
      available && (status?.rollback_available || status?.preview)
        ? createElement(
            'button',
            { type: 'button', disabled, onClick: () => props.onRollback?.() },
            status.preview ? 'Sair do preview' : 'Rollback offline',
          )
        : null,
      planId
        ? createElement(
            'button',
            { type: 'button', disabled, onClick: () => props.onApply?.() },
            'Aplicar plano',
          )
        : null,
      planId
        ? createElement(
            'button',
            { type: 'button', disabled, onClick: () => props.onCancel?.() },
            'Cancelar plano',
          )
        : null,
      available
        ? createElement(
            'button',
            { type: 'button', disabled, onClick: () => props.onUninstall?.() },
            'Desinstalar',
          )
        : null,
    ),
    available
      ? createElement(
          'div',
          { className: 'zerodeck-qam-manage-controls' },
          createElement('input', {
            'aria-label': 'Versão específica',
            placeholder: 'v0.2.0',
            value: exactVersion,
            onChange: (event: { target: { value: string } }) => setExactVersion(event.target.value),
          }),
          createElement(
            'button',
            { type: 'button', disabled, onClick: exactTarget },
            'Instalar versão',
          ),
          createElement('input', {
            'aria-label': 'PR do preview',
            placeholder: 'PR',
            inputMode: 'numeric',
            value: previewPr,
            onChange: (event: { target: { value: string } }) => setPreviewPr(event.target.value),
          }),
          createElement(
            'label',
            null,
            createElement('input', {
              type: 'checkbox',
              checked: previewFull,
              onChange: (event: { target: { checked: boolean } }) =>
                setPreviewFull(event.target.checked),
            }),
            ' Full',
          ),
          createElement(
            'button',
            { type: 'button', disabled, onClick: previewTarget },
            'Instalar preview',
          ),
        )
      : null,
    planId
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint', 'data-testid': 'zerodeck-plan' },
          `Plano: ${planId}`,
        )
      : null,
    status?.admin_authorization === 'cli-only'
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint' },
          'Autorize no Desktop Mode com o comando acima; depois volte ao painel e aplique o plano.',
        )
      : null,
    status?.admin_authorization === 'polkit'
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint' },
          'Autorize com o comando acima; depois volte ao painel e aplique o plano.',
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
