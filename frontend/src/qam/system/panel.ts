import { createElement, type ReactNode, useState } from 'react';

import { remoteWarning, snapshotOf, systemAccess } from './state.ts';
import type {
  AdminAction,
  AdminOperation,
  AdminPlan,
  InstalledIdentity,
  ReleaseTarget,
  SystemRemoteMeta,
  SystemRemoteState,
  SystemSnapshot,
  SystemStatus,
} from './types.ts';

export interface SystemPanelProps {
  /** Single consolidated remote state. When provided, no legacy props are consulted. */
  state?: SystemRemoteState;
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

/** Formats a root-owned Unix timestamp without letting a bad value blank the panel. */
function formatTimestamp(seconds: number | null | undefined): string {
  if (typeof seconds !== 'number' || !Number.isFinite(seconds)) return 'data inválida';
  const milliseconds = seconds * 1000;
  if (!Number.isFinite(milliseconds) || Math.abs(milliseconds) > 8.64e15) {
    return 'data inválida';
  }
  const date = new Date(milliseconds);
  return Number.isNaN(date.getTime()) ? 'data inválida' : date.toISOString();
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
    fact('Expira em', formatTimestamp(plan.expires_at)),
    fact(
      'Autorização externa',
      plan.authorized_at ? `registrada em ${formatTimestamp(plan.authorized_at)}` : 'pendente',
    ),
  );
}

function remoteStateFromLegacyProps(props: SystemPanelProps): SystemRemoteState {
  const status = props.status ?? null;
  if (!status) return { kind: 'loading' };
  const meta: SystemRemoteMeta | undefined = status.remote;
  const snapshot: SystemSnapshot = {
    status,
    // An explicit null means the consolidated snapshot cleared the value; only an absent prop
    // falls back to fields embedded in the status wire object (direct legacy tests).
    operation: props.operation !== undefined ? props.operation : (status.operation ?? null),
    plan: props.plan !== undefined ? props.plan : (status.pending_plan ?? null),
    authorizationCommand: props.authorizationCommand ?? null,
  };
  switch (meta?.kind) {
    case 'loading':
      return { kind: 'loading' };
    case 'stale':
      return { kind: 'stale', snapshot, reason: meta.reason ?? 'estado remoto' };
    case 'incompatible':
      return {
        kind: 'incompatible',
        reason: meta.reason ?? 'contrato incompatível',
        snapshot,
      };
    case 'disconnected':
      return {
        kind: 'disconnected',
        reason: meta.reason ?? 'conexão perdida',
        snapshot,
      };
    case 'indeterminate':
      return {
        kind: 'indeterminate',
        snapshot,
        reason: meta.reason ?? 'resultado desconhecido',
        operationId: meta.operationId ?? null,
      };
    case 'fresh':
    case undefined:
      return { kind: 'fresh', snapshot };
  }
}

function installedVersion(installed: InstalledIdentity | null | undefined): string {
  return installed?.version ?? 'desconhecida';
}

/** ZeroDeck lifecycle panel. Every privileged action still requires an external approval. */
export function SystemPanel(props: SystemPanelProps): ReactNode {
  const state = props.state ?? remoteStateFromLegacyProps(props);
  const snapshot = snapshotOf(state);
  const status = snapshot?.status ?? null;
  const operation = snapshot?.operation ?? null;
  const plan = snapshot?.plan ?? null;
  const planId = plan?.id ?? null;
  const authorizationCommandValue = snapshot?.authorizationCommand ?? null;
  const access = systemAccess(state, props.busy ?? false);
  const warning = remoteWarning(state);
  const showAdminControls = status !== null && status.admin_authorization !== 'unavailable';
  const interactive = !props.busy && !access.operationActive && access.fresh && access.adminCapable;
  const [exactVersion, setExactVersion] = useState('');
  const [previewPr, setPreviewPr] = useState('');
  const [previewFull, setPreviewFull] = useState(false);
  const previewActive = status?.preview !== null && status?.preview !== undefined;
  const planPending = planId !== null;
  // A preview owns the active generation; channel and exact-version plans are rejected until it is
  // left. The preview-return control stays available.
  const channelDisabled = !interactive || previewActive;
  const disabled = !interactive;
  const checkDisabled = !interactive || !access.canCheck;
  // The single plan slot rejects a second plan. Keep the current plan and its command intact.
  const planDisabled = channelDisabled || planPending;
  const exactValid = /^v?[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.-]+)?$/.test(exactVersion.trim());
  const previewValid = /^[1-9][0-9]*$/.test(previewPr.trim());
  // The daemon includes the plan id in the command. A command for another plan is stale.
  const authorizationCommand =
    authorizationCommandValue && planId && authorizationCommandValue.includes(planId)
      ? authorizationCommandValue
      : null;
  const showAuthorizationHint = Boolean(authorizationCommand) && !plan?.authorized_at;

  const switchTarget = (target: ReleaseTarget) => props.onSwitch?.(target);
  const exactTarget = (): void => {
    if (!exactValid) return;
    switchTarget({ kind: 'exact_version', version: exactVersion.trim() });
  };
  const previewTarget = (): void => {
    if (!previewValid) return;
    switchTarget({ kind: 'preview', pr: Number(previewPr.trim()), full: previewFull });
  };

  return createElement(
    'div',
    { className: 'zerodeck-qam-system', 'data-testid': 'zerodeck-system-panel' },
    createElement('h3', null, 'ZeroDeck'),
    warning
      ? createElement(
          'p',
          {
            className: 'zerodeck-qam-hint zerodeck-qam-warn',
            'data-testid': 'zerodeck-system-remote-state',
            'data-state': state.kind,
          },
          warning,
        )
      : null,
    fact('Em execução', installedVersion(status?.installed)),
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
    authorizationCommand
      ? createElement(
          'pre',
          { className: 'zerodeck-qam-command', 'data-testid': 'zerodeck-authorization-command' },
          authorizationCommand,
        )
      : null,
    createElement(
      'div',
      { className: 'zerodeck-qam-actions' },
      createElement(
        'button',
        { type: 'button', disabled: checkDisabled, onClick: () => props.onCheck?.() },
        props.busy ? 'Working…' : 'Verificar atualizações',
      ),
      showAdminControls
        ? createElement(
            'button',
            {
              type: 'button',
              disabled: planDisabled || status?.pinned,
              onClick: () => props.onPlanUpgrade?.(),
            },
            'Atualizar canal',
          )
        : null,
      showAdminControls
        ? createElement(
            'button',
            {
              type: 'button',
              disabled: planDisabled,
              onClick: () => switchTarget({ kind: 'stable' }),
            },
            'Stable',
          )
        : null,
      showAdminControls
        ? createElement(
            'button',
            {
              type: 'button',
              disabled: planDisabled,
              onClick: () => switchTarget({ kind: 'beta' }),
            },
            'Beta',
          )
        : null,
      showAdminControls && (status?.rollback_available || status?.preview)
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
      showAdminControls
        ? createElement(
            'button',
            { type: 'button', disabled: planDisabled, onClick: () => props.onUninstall?.() },
            'Desinstalar',
          )
        : null,
    ),
    showAdminControls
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
            { type: 'button', disabled: planDisabled || !exactValid, onClick: exactTarget },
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
            { type: 'button', disabled: planDisabled || !previewValid, onClick: previewTarget },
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
    showAuthorizationHint && status?.admin_authorization === 'cli-only'
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint' },
          'Autorize no Desktop Mode com o comando acima; depois volte ao painel e aplique o plano.',
        )
      : null,
    showAuthorizationHint && status?.admin_authorization === 'polkit'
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
