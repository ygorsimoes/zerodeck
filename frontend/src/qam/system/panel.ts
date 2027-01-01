/**
 * React presentation of QAM system administration status and actions.
 *
 * Accepts either one consolidated remote state or legacy individual props; base policy gates come
 * from `systemAccess`, with additional status and local-form guards on individual buttons.
 */

import { createElement, type ReactNode, useState } from 'react';

import { Button, Field, type FieldControlProps, Toggle } from '../../ui/index.ts';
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

/** Inputs for the system panel; `state` supersedes the legacy status/operation/plan props. */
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
  if (typeof seconds !== 'number' || !Number.isFinite(seconds)) return 'invalid date';
  const milliseconds = seconds * 1000;
  if (!Number.isFinite(milliseconds) || Math.abs(milliseconds) > 8.64e15) {
    return 'invalid date';
  }
  const date = new Date(milliseconds);
  return Number.isNaN(date.getTime()) ? 'invalid date' : date.toISOString();
}

function operationText(operation: AdminOperation | null | undefined): string | null {
  if (!operation) return null;
  if (operation.phase === 'downloading' && typeof operation.progress === 'number') {
    return `${operation.phase} · ${operation.progress}%`;
  }
  return operation.phase;
}

function actionText(action: AdminAction | undefined): string {
  if (!action) return 'unknown';
  switch (action.kind) {
    case 'check_updates':
      return 'Check for updates';
    case 'upgrade':
      return 'Update channel';
    case 'switch':
      switch (action.target.kind) {
        case 'stable':
          return 'Switch to Stable';
        case 'beta':
          return 'Switch to Beta';
        case 'exact_version':
          return `Install version ${action.target.version}`;
        case 'preview':
          return `Preview PR #${action.target.pr}${action.target.full ? ' (Full)' : ''}`;
      }
      break;
    case 'rollback':
      return 'Rollback';
    case 'uninstall':
      return 'Uninstall';
  }
  return 'unknown';
}

function planDetails(plan: AdminPlan): ReactNode {
  const target = plan.target;
  const from = plan.from;
  const preview = target?.preview;
  return createElement(
    'details',
    { className: 'zerodeck-qam-manage', 'data-testid': 'zerodeck-plan-details' },
    createElement('summary', null, 'Plan details'),
    fact('Action', actionText(plan.action)),
    fact('Source', from ? `${from.version} (${from.build_id})` : 'no confirmed generation'),
    fact('Destination', target?.version ?? 'rollback / removal'),
    target?.channel ? fact('Target channel', target.channel) : null,
    target?.digest ? fact('Managed digest', target.digest) : null,
    target?.host_digest ? fact('Host digest', target.host_digest) : null,
    preview ? fact('Preview', `PR #${preview.pr} · ${preview.commit} · ${preview.scope}`) : null,
    plan.source_generation ? fact('Source generation', plan.source_generation) : null,
    plan.source_anchor ? fact('Return anchor', plan.source_anchor) : null,
    fact('Expires at', formatTimestamp(plan.expires_at)),
    fact(
      'External authorization',
      plan.authorized_at ? `recorded at ${formatTimestamp(plan.authorized_at)}` : 'pending',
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
      return { kind: 'stale', snapshot, reason: meta.reason ?? 'remote state' };
    case 'incompatible':
      return {
        kind: 'incompatible',
        reason: meta.reason ?? 'incompatible contract',
        snapshot,
      };
    case 'disconnected':
      return {
        kind: 'disconnected',
        reason: meta.reason ?? 'connection lost',
        snapshot,
      };
    case 'indeterminate':
      return {
        kind: 'indeterminate',
        snapshot,
        reason: meta.reason ?? 'unknown result',
        operationId: meta.operationId ?? null,
      };
    case 'fresh':
    case undefined:
      return { kind: 'fresh', snapshot };
  }
}

function installedVersion(installed: InstalledIdentity | null | undefined): string {
  return installed?.version ?? 'unknown';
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
  // In-flight "Check for updates" stays focusable through `busy`; only an invalid policy disables it.
  const checkPolicyValid =
    access.fresh && access.compatible && access.adminCapable && !access.operationActive;
  const [exactVersion, setExactVersion] = useState('');
  const [previewPr, setPreviewPr] = useState('');
  const [previewFull, setPreviewFull] = useState(false);
  const previewActive = status?.preview !== null && status?.preview !== undefined;
  const planPending = planId !== null;
  // A preview owns the active generation; channel and exact-version plans are rejected until it is
  // left. The preview-return control stays available.
  const channelDisabled = !interactive || previewActive;
  const disabled = !interactive;
  const checkDisabled = !checkPolicyValid;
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
    createElement('h3', { id: 'zerodeck-tab-heading-system', tabIndex: -1 }, 'ZeroDeck'),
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
    fact('Running', installedVersion(status?.installed)),
    fact('Build', status?.installed?.build_id ?? 'unknown'),
    fact('Selected channel', status?.selected_channel ?? 'unknown'),
    fact('Available version', status?.available?.version ?? 'none'),
    fact('Rollback available', status?.rollback_available ? 'yes' : 'no'),
    status?.preview
      ? fact('Active preview', `PR #${status.preview.pr} · ${status.preview.scope}`)
      : null,
    fact(
      'Authorization',
      status?.admin_authorization === 'polkit'
        ? 'Polkit'
        : status?.admin_authorization === 'cli-only'
          ? 'Desktop Mode'
          : 'unavailable',
    ),
    operation
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint', 'data-testid': 'zerodeck-operation' },
          `Operation: ${operationText(operation)}${operation.error ? ` · ${operation.error}` : ''}`,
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
        Button,
        {
          variant: 'primary',
          disabled: checkDisabled,
          busy: Boolean(props.busy),
          onClick: () => props.onCheck?.(),
        },
        props.busy ? 'Working…' : 'Check for updates',
      ),
      showAdminControls
        ? createElement(
            Button,
            {
              variant: 'secondary',
              disabled: planDisabled || status?.pinned,
              onClick: () => props.onPlanUpgrade?.(),
            },
            'Update channel',
          )
        : null,
      showAdminControls
        ? createElement(
            Button,
            {
              variant: 'secondary',
              disabled: planDisabled,
              onClick: () => switchTarget({ kind: 'stable' }),
            },
            'Stable',
          )
        : null,
      showAdminControls
        ? createElement(
            Button,
            {
              variant: 'secondary',
              disabled: planDisabled,
              onClick: () => switchTarget({ kind: 'beta' }),
            },
            'Beta',
          )
        : null,
      showAdminControls && (status?.rollback_available || status?.preview)
        ? createElement(
            Button,
            {
              variant: 'secondary',
              disabled,
              onClick: () => props.onRollback?.(),
            },
            status.preview ? 'Leave preview' : 'Offline rollback',
          )
        : null,
      planId
        ? createElement(
            Button,
            { variant: 'primary', disabled, onClick: () => props.onApply?.() },
            'Apply plan',
          )
        : null,
      planId
        ? createElement(
            Button,
            { variant: 'secondary', disabled, onClick: () => props.onCancel?.() },
            'Cancel plan',
          )
        : null,
      showAdminControls
        ? createElement(
            Button,
            {
              variant: 'danger',
              disabled: planDisabled,
              onClick: () => props.onUninstall?.(),
            },
            'Uninstall',
          )
        : null,
    ),
    showAdminControls
      ? createElement(
          'div',
          { className: 'zerodeck-qam-manage-controls' },
          createElement(Field, {
            id: 'zerodeck-exact-version',
            label: 'Exact version',
            renderControl: (control: FieldControlProps) =>
              createElement('input', {
                ...control,
                'aria-label': 'Exact version',
                placeholder: 'v0.2.0',
                value: exactVersion,
                onChange: (event: { target: { value: string } }) =>
                  setExactVersion(event.target.value),
              }),
          }),
          createElement(
            Button,
            { variant: 'secondary', disabled: planDisabled || !exactValid, onClick: exactTarget },
            'Install version',
          ),
          createElement(Field, {
            id: 'zerodeck-preview-pr',
            label: 'Preview PR',
            renderControl: (control: FieldControlProps) =>
              createElement('input', {
                ...control,
                'aria-label': 'Preview PR',
                placeholder: 'PR',
                inputMode: 'numeric',
                value: previewPr,
                onChange: (event: { target: { value: string } }) =>
                  setPreviewPr(event.target.value),
              }),
          }),
          createElement(Toggle, {
            label: 'Full',
            checked: previewFull,
            onChange: setPreviewFull,
          }),
          createElement(
            Button,
            {
              variant: 'primary',
              disabled: planDisabled || !previewValid,
              onClick: previewTarget,
            },
            'Install preview',
          ),
        )
      : null,
    planId
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint', 'data-testid': 'zerodeck-plan' },
          `Plan: ${planId}`,
        )
      : null,
    showAuthorizationHint && status?.admin_authorization === 'cli-only'
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint' },
          'Authorize in Desktop Mode with the command above, then return to the panel and apply the plan.',
        )
      : null,
    showAuthorizationHint && status?.admin_authorization === 'polkit'
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint' },
          'Authorize with the command above, then return to the panel and apply the plan.',
        )
      : null,
    status?.admin_authorization === 'unavailable'
      ? createElement(
          'p',
          { className: 'zerodeck-qam-hint' },
          'No authorization mechanism is installed. Use zerodeckctl in Desktop Mode.',
        )
      : null,
  );
}
