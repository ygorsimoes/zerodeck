/**
 * Runtime validation for the wire DTOs generated from `zerodeck-protocol`.
 *
 * The daemon is a separate executable and every WebSocket/HTTP reply crosses an untrusted boundary.
 * These parsers reject malformed or stale-contract payloads with {@link ProtocolValidationError}
 * instead of letting partial objects reach UI state. u64 wire fields are generated as TypeScript
 * `number`; values outside the IEEE-754 safe-integer range are rejected because they cannot be
 * represented without silent precision loss.
 */

import type {
  AdminAction,
  AdminAuthorization,
  AdminCancelResult,
  AdminCheckResult,
  AdminOperation,
  AdminPhase,
  AdminPlan,
  CefClientStatus,
  CefFailure,
  CefMarkerState,
  CefStatus,
  CefStatusReply,
  InstalledIdentity,
  InstalledInfo,
  PlannedTarget,
  PluginHealthEntry,
  PluginLoadType,
  PluginState,
  PluginSummary,
  PreviewIdentity,
  PreviewScope,
  QamPhase,
  QamStatus,
  QamSurface,
  ReleaseTarget,
  SteamEnvironment,
  SteamOsRelease,
  SystemStatus,
  UpdateCheckFailure,
  UpdateCheckReport,
  UpdateOutcome,
  UpdateStatus,
  UpdateStatusNever,
  UpdateStatusReply,
  UpdateStatusUnreadable,
} from './generated/index.ts';

/** Wire schema version accepted for `zerodeck/system/status` replies. */
export const PROTOCOL_SYSTEM_STATUS_SCHEMA = 1;
/** Wire schema version accepted for admin plan and operation replies. */
export const PROTOCOL_ADMIN_SCHEMA = 1;
/** Wire schema version accepted for `zerodeck/update_status` replies. */
export const PROTOCOL_UPDATE_STATUS_SCHEMA = 1;

const MAX_SAFE_INTEGER = Number.MAX_SAFE_INTEGER;
const MAX_U32 = 0xffff_ffff;
const MAX_U8 = 0xff;

/** Error thrown when a wire reply does not match its generated protocol contract. */
export class ProtocolValidationError extends Error {
  readonly code = 'ProtocolValidationError';
  readonly path: string;

  constructor(message: string, path: string) {
    super(`${message} at ${path}`);
    this.name = 'ProtocolValidationError';
    this.path = path;
  }
}

type JsonRecord = Record<string, unknown>;
type IntegerOptions = { min?: number; max?: number };

function fail(path: string, message: string): never {
  throw new ProtocolValidationError(message, path);
}

function record(value: unknown, path: string): JsonRecord {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) {
    fail(path, 'expected object');
  }
  return value as JsonRecord;
}

function own(container: JsonRecord, key: string): boolean {
  return Object.hasOwn(container, key);
}

function required(container: JsonRecord, key: string, path: string): unknown {
  if (!own(container, key)) fail(path, `missing required field \`${key}\``);
  return container[key];
}

function string(value: unknown, path: string): string {
  if (typeof value !== 'string') fail(path, 'expected string');
  return value;
}

function nonEmptyString(value: unknown, path: string): string {
  const result = string(value, path);
  if (result.length === 0) fail(path, 'expected non-empty string');
  return result;
}

function bool(value: unknown, path: string): boolean {
  if (typeof value !== 'boolean') fail(path, 'expected boolean');
  return value;
}

function integer(value: unknown, path: string, options: IntegerOptions = {}): number {
  if (typeof value !== 'number' || !Number.isInteger(value)) {
    fail(path, 'expected integer');
  }
  if (!Number.isSafeInteger(value)) {
    fail(path, 'integer is outside the JavaScript safe-integer range');
  }
  if (value < (options.min ?? -MAX_SAFE_INTEGER) || value > (options.max ?? MAX_SAFE_INTEGER)) {
    fail(path, 'integer is out of range');
  }
  return value;
}

function safeU64(value: unknown, path: string): number {
  return integer(value, path, { min: 0, max: MAX_SAFE_INTEGER });
}

function u32(value: unknown, path: string): number {
  return integer(value, path, { min: 0, max: MAX_U32 });
}

function integerEnum<T extends number>(value: unknown, path: string, allowed: readonly T[]): T {
  const parsed = integer(value, path);
  if (!allowed.includes(parsed as T)) fail(path, 'unsupported enum value');
  return parsed as T;
}

function finiteNumber(value: unknown, path: string): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) fail(path, 'expected finite number');
  return value;
}

function array<T>(
  value: unknown,
  path: string,
  parseItem: (item: unknown, path: string) => T,
): T[] {
  if (!Array.isArray(value)) fail(path, 'expected array');
  return value.map((item, index) => parseItem(item, `${path}[${index}]`));
}

function enumValue<T extends string>(value: unknown, path: string, allowed: readonly T[]): T {
  if (typeof value !== 'string' || !allowed.includes(value as T)) {
    fail(path, 'unsupported enum value');
  }
  return value as T;
}

function optional<T>(
  container: JsonRecord,
  key: string,
  path: string,
  parse: (value: unknown, path: string) => T,
): T | null | undefined {
  if (!own(container, key)) return undefined;
  const value = container[key];
  if (value === null) return null;
  return parse(value, `${path}.${key}`);
}

function assignOptional<T extends object, K extends string, V>(
  target: T,
  key: K,
  value: V | undefined,
): T & { [P in K]?: V } {
  if (value !== undefined) {
    Object.assign(target, { [key]: value });
  }
  return target as T & { [P in K]?: V };
}

const ADMIN_AUTHORIZATIONS = ['polkit', 'cli-only', 'unavailable'] as const;
const ADMIN_PHASES = [
  'idle',
  'checking',
  'downloading',
  'verifying',
  'applying',
  'reconnecting',
  'succeeded',
  'failed',
  'rolled_back',
] as const;
const QAM_SURFACES = ['none', 'native', 'overlay'] as const;
const QAM_PHASES = ['waiting', 'prepared', 'ready', 'degraded', 'failed'] as const;
const PREVIEW_SCOPES = ['managed', 'full'] as const;
const UPDATE_OUTCOMES = ['up_to_date', 'available', 'failed'] as const;
const UPDATE_FAILURES = ['unreachable', 'rejected', 'expired', 'invalid'] as const;
const CEF_MARKERS = ['present', 'absent', 'invalid', 'unknown'] as const;
const CEF_STATES = [
  'waiting_for_steam',
  'attaching',
  'bootstrapping',
  'active',
  'incompatible',
  'backoff',
  'safe_mode',
  'disabled',
] as const;
const CEF_CLIENT_RUNTIMES = ['unknown', 'ready', 'incompatible'] as const;
const PLUGIN_STATES = [
  'Stopped',
  'Starting',
  'Running',
  'BackingOff',
  'Failed',
  'Stopping',
] as const;
const ADMIN_CHANNELS = ['stable', 'beta', 'testing'] as const;

/** Parses the closed wire enum of admin authorization modes. */
export function parseAdminAuthorization(value: unknown, path = '$'): AdminAuthorization {
  return enumValue(value, path, ADMIN_AUTHORIZATIONS);
}

/** Parses the closed wire enum of administration operation phases. */
export function parseAdminPhase(value: unknown, path = '$'): AdminPhase {
  return enumValue(value, path, ADMIN_PHASES);
}

/** Parses which surface (`none`, `native` or `overlay`) currently owns the QAM panel. */
export function parseQamSurface(value: unknown, path = '$'): QamSurface {
  return enumValue(value, path, QAM_SURFACES);
}

/** Parses the QAM lifecycle phase from the daemon's status payload. */
export function parseQamPhase(value: unknown, path = '$'): QamPhase {
  return enumValue(value, path, QAM_PHASES);
}

/** Parses the preview scope union (`managed` or `full`). */
export function parsePreviewScope(value: unknown, path = '$'): PreviewScope {
  return enumValue(value, path, PREVIEW_SCOPES);
}

/** Parses the coarse outcome of an update check. */
export function parseUpdateOutcome(value: unknown, path = '$'): UpdateOutcome {
  return enumValue(value, path, UPDATE_OUTCOMES);
}

/** Parses why an update check failed. */
export function parseUpdateCheckFailure(value: unknown, path = '$'): UpdateCheckFailure {
  return enumValue(value, path, UPDATE_FAILURES);
}

/** Parses the CEF marker state observed by the daemon. */
export function parseCefMarkerState(value: unknown, path = '$'): CefMarkerState {
  return enumValue(value, path, CEF_MARKERS);
}

/** Parses the capitalized plugin lifecycle state reported by the daemon. */
export function parsePluginState(value: unknown, path = '$'): PluginState {
  return enumValue(value, path, PLUGIN_STATES);
}

/** Parses the numeric plugin load type (legacy IIFE or ES module). */
export function parsePluginLoadType(value: unknown, path = '$'): PluginLoadType {
  return integerEnum(value, path, [0, 1] as const);
}

function parseChannel(value: unknown, path: string): string {
  return enumValue(value, path, ADMIN_CHANNELS);
}

function isExactVersion(value: string): boolean {
  return /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/.test(
    value,
  );
}

/**
 * Parses a closed {@link ReleaseTarget} union. `exact_version` requires a SemVer string and
 * `preview` a positive PR number plus `full` flag; unknown kinds are rejected, while unexpected
 * fields are ignored.
 */
export function parseReleaseTarget(value: unknown, path = '$'): ReleaseTarget {
  const target = record(value, path);
  const kind = string(required(target, 'kind', path), `${path}.kind`);
  switch (kind) {
    case 'stable':
      return { kind: 'stable' };
    case 'beta':
      return { kind: 'beta' };
    case 'exact_version': {
      const version = nonEmptyString(required(target, 'version', path), `${path}.version`);
      if (!isExactVersion(version)) fail(`${path}.version`, 'expected exact SemVer version');
      return { kind: 'exact_version', version };
    }
    case 'preview': {
      const pr = integer(required(target, 'pr', path), `${path}.pr`, {
        min: 1,
        max: MAX_SAFE_INTEGER,
      });
      const full = bool(required(target, 'full', path), `${path}.full`);
      return { kind: 'preview', pr, full };
    }
    default:
      return fail(`${path}.kind`, 'unsupported release target');
  }
}

/** Parses the closed {@link AdminAction} union; channel overrides use the admin channel enum. */
export function parseAdminAction(value: unknown, path = '$'): AdminAction {
  const action = record(value, path);
  const kind = string(required(action, 'kind', path), `${path}.kind`);
  switch (kind) {
    case 'check_updates':
    case 'upgrade': {
      const channel = optional(action, 'channel', path, parseChannel);
      return channel === undefined ? { kind } : { kind, channel: channel as string | null };
    }
    case 'switch':
      return {
        kind: 'switch',
        target: parseReleaseTarget(required(action, 'target', path), `${path}.target`),
      };
    case 'rollback':
      return { kind: 'rollback' };
    case 'uninstall':
      return { kind: 'uninstall' };
    default:
      return fail(`${path}.kind`, 'unsupported admin action');
  }
}

/** Parses an installed generation identity; optional fields stay absent when the wire omits them. */
export function parseInstalledIdentity(value: unknown, path = '$'): InstalledIdentity {
  const input = record(value, path);
  const result: Record<string, unknown> = {
    version: nonEmptyString(required(input, 'version', path), `${path}.version`),
    build_id: nonEmptyString(required(input, 'build_id', path), `${path}.build_id`),
  };
  return assignOptional(
    assignOptional(result, 'channel', optional(input, 'channel', path, nonEmptyString)),
    'digest',
    optional(input, 'digest', path, nonEmptyString),
  ) as unknown as InstalledIdentity;
}

/** Parses the PR, commit and scope that identify an installed or planned preview. */
export function parsePreviewIdentity(value: unknown, path = '$'): PreviewIdentity {
  const input = record(value, path);
  return {
    pr: integer(required(input, 'pr', path), `${path}.pr`, {
      min: 1,
      max: MAX_SAFE_INTEGER,
    }),
    commit: nonEmptyString(required(input, 'commit', path), `${path}.commit`),
    scope: parsePreviewScope(required(input, 'scope', path), `${path}.scope`),
  };
}

/** Parses a planned destination, preserving optional channel, digest and preview metadata. */
export function parsePlannedTarget(value: unknown, path = '$'): PlannedTarget {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    version: nonEmptyString(required(input, 'version', path), `${path}.version`),
  };
  result = assignOptional(result, 'channel', optional(input, 'channel', path, nonEmptyString));
  result = assignOptional(result, 'digest', optional(input, 'digest', path, nonEmptyString));
  result = assignOptional(
    result,
    'host_digest',
    optional(input, 'host_digest', path, nonEmptyString),
  );
  result = assignOptional(
    result,
    'preview',
    optional(input, 'preview', path, parsePreviewIdentity),
  );
  return result as unknown as PlannedTarget;
}

function parseSchema(value: unknown, path: string, expected: number, label: string): number {
  const schema = u32(value, path);
  if (schema !== expected) fail(path, `unsupported ${label} schema ${schema}`);
  return schema;
}

/**
 * Parses an administration plan, enforcing the shared admin schema, non-empty identifiers, valid
 * timestamps and authorization mode before the QAM may display or act on it.
 */
export function parseAdminPlan(value: unknown, path = '$'): AdminPlan {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    schema: parseSchema(
      required(input, 'schema', path),
      `${path}.schema`,
      PROTOCOL_ADMIN_SCHEMA,
      'admin plan',
    ),
    id: nonEmptyString(required(input, 'id', path), `${path}.id`),
    operation_id: nonEmptyString(required(input, 'operation_id', path), `${path}.operation_id`),
    action: parseAdminAction(required(input, 'action', path), `${path}.action`),
  };
  result = assignOptional(result, 'from', optional(input, 'from', path, parseInstalledIdentity));
  result = assignOptional(result, 'target', optional(input, 'target', path, parsePlannedTarget));
  result = assignOptional(
    result,
    'source_generation',
    optional(input, 'source_generation', path, nonEmptyString),
  );
  result = assignOptional(
    result,
    'source_anchor',
    optional(input, 'source_anchor', path, nonEmptyString),
  );
  result.authorization = parseAdminAuthorization(
    required(input, 'authorization', path),
    `${path}.authorization`,
  );
  result.created_at = safeU64(required(input, 'created_at', path), `${path}.created_at`);
  result.expires_at = safeU64(required(input, 'expires_at', path), `${path}.expires_at`);
  result = assignOptional(result, 'authorized_at', optional(input, 'authorized_at', path, safeU64));
  result.consumed = bool(required(input, 'consumed', path), `${path}.consumed`);
  return result as unknown as AdminPlan;
}

/** Parses an administration operation snapshot, with bounded progress and optional error text. */
export function parseAdminOperation(value: unknown, path = '$'): AdminOperation {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    schema: parseSchema(
      required(input, 'schema', path),
      `${path}.schema`,
      PROTOCOL_ADMIN_SCHEMA,
      'admin operation',
    ),
    id: nonEmptyString(required(input, 'id', path), `${path}.id`),
    plan_id: nonEmptyString(required(input, 'plan_id', path), `${path}.plan_id`),
    action: parseAdminAction(required(input, 'action', path), `${path}.action`),
    phase: parseAdminPhase(required(input, 'phase', path), `${path}.phase`),
  };
  result = assignOptional(
    result,
    'progress',
    optional(input, 'progress', path, (item, itemPath) =>
      integer(item, itemPath, { min: 0, max: MAX_U8 }),
    ),
  );
  result = assignOptional(result, 'message', optional(input, 'message', path, string));
  result.started_at = safeU64(required(input, 'started_at', path), `${path}.started_at`);
  result = assignOptional(result, 'finished_at', optional(input, 'finished_at', path, safeU64));
  result = assignOptional(result, 'error', optional(input, 'error', path, string));
  return result as unknown as AdminOperation;
}

/** Parses the structured QAM lifecycle readiness fields and optional sanitized reason. */
export function parseQamStatus(value: unknown, path = '$'): QamStatus {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    surface: parseQamSurface(required(input, 'surface', path), `${path}.surface`),
    phase: parseQamPhase(required(input, 'phase', path), `${path}.phase`),
    registered: bool(required(input, 'registered', path), `${path}.registered`),
    mounted: bool(required(input, 'mounted', path), `${path}.mounted`),
    visible: bool(required(input, 'visible', path), `${path}.visible`),
  };
  result = assignOptional(result, 'reason', optional(input, 'reason', path, string));
  return result as unknown as QamStatus;
}

/** Parses the installed version/build identity plus safe-mode and Python host readiness flags. */
export function parseInstalledInfo(value: unknown, path = '$'): InstalledInfo {
  const input = record(value, path);
  return {
    version: nonEmptyString(required(input, 'version', path), `${path}.version`),
    build_id: nonEmptyString(required(input, 'build_id', path), `${path}.build_id`),
    safe_mode: bool(required(input, 'safe_mode', path), `${path}.safe_mode`),
    python_host_ready: bool(
      required(input, 'python_host_ready', path),
      `${path}.python_host_ready`,
    ),
  };
}

/** Parses the version, digest and channel of an available update. */
export function parseAvailableUpdate(
  value: unknown,
  path = '$',
): NonNullable<UpdateStatus['available']> {
  const input = record(value, path);
  return {
    version: nonEmptyString(required(input, 'version', path), `${path}.version`),
    digest: nonEmptyString(required(input, 'digest', path), `${path}.digest`),
    channel: nonEmptyString(required(input, 'channel', path), `${path}.channel`),
  };
}

/** Parses a recorded update check, validating its schema and coherent optional fields. */
export function parseUpdateStatus(value: unknown, path = '$'): UpdateStatus {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    schema: parseSchema(
      required(input, 'schema', path),
      `${path}.schema`,
      PROTOCOL_UPDATE_STATUS_SCHEMA,
      'update status',
    ),
    checked_at: safeU64(required(input, 'checked_at', path), `${path}.checked_at`),
    channel: nonEmptyString(required(input, 'channel', path), `${path}.channel`),
    outcome: parseUpdateOutcome(required(input, 'outcome', path), `${path}.outcome`),
  };
  result = assignOptional(
    result,
    'available',
    optional(input, 'available', path, parseAvailableUpdate),
  );
  result = assignOptional(result, 'valid_until', optional(input, 'valid_until', path, safeU64));
  result = assignOptional(
    result,
    'failure',
    optional(input, 'failure', path, parseUpdateCheckFailure),
  );
  return result as unknown as UpdateStatus;
}

/** Parses the update-check union: `never`, `unreadable` or a full validated status report. */
export function parseUpdateCheckReport(value: unknown, path = '$'): UpdateCheckReport {
  const input = record(value, path);
  const outcome = string(required(input, 'outcome', path), `${path}.outcome`);
  if (outcome === 'never') {
    const parsed: UpdateStatusNever = { outcome: 'never' };
    return parsed;
  }
  if (outcome === 'unreadable') {
    const parsed: UpdateStatusUnreadable = { outcome: 'unreadable' };
    return parsed;
  }
  return parseUpdateStatus(input, path);
}

/** Parses the combined `zerodeck/update_status` reply (installed identity plus update check). */
export function parseUpdateStatusReply(value: unknown, path = '$'): UpdateStatusReply {
  const input = record(value, path);
  return {
    installed: parseInstalledInfo(required(input, 'installed', path), `${path}.installed`),
    update: parseUpdateCheckReport(required(input, 'update', path), `${path}.update`),
  };
}

/** Parses an admin check result, including the optional operation already in progress. */
export function parseAdminCheckResult(value: unknown, path = '$'): AdminCheckResult {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    update: parseUpdateStatus(required(input, 'update', path), `${path}.update`),
  };
  result = assignOptional(
    result,
    'operation',
    optional(input, 'operation', path, parseAdminOperation),
  );
  return result as unknown as AdminCheckResult;
}

/**
 * Parses the full system status snapshot, enforcing the shared schema and validating nested
 * installed identity, available target, preview, operation, pending plan, QAM, authorization and
 * capability data.
 */
export function parseSystemStatus(value: unknown, path = '$'): SystemStatus {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    schema: parseSchema(
      required(input, 'schema', path),
      `${path}.schema`,
      PROTOCOL_SYSTEM_STATUS_SCHEMA,
      'system status',
    ),
  };
  result = assignOptional(
    result,
    'installed',
    optional(input, 'installed', path, parseInstalledIdentity),
  );
  result = assignOptional(
    result,
    'selected_channel',
    optional(input, 'selected_channel', path, nonEmptyString),
  );
  result = assignOptional(
    result,
    'available',
    optional(input, 'available', path, parsePlannedTarget),
  );
  result.rollback_available = bool(
    required(input, 'rollback_available', path),
    `${path}.rollback_available`,
  );
  result.pinned = bool(required(input, 'pinned', path), `${path}.pinned`);
  result = assignOptional(
    result,
    'preview',
    optional(input, 'preview', path, parsePreviewIdentity),
  );
  result = assignOptional(
    result,
    'operation',
    optional(input, 'operation', path, parseAdminOperation),
  );
  result = assignOptional(
    result,
    'pending_plan',
    optional(input, 'pending_plan', path, parseAdminPlan),
  );
  result.qam = parseQamStatus(required(input, 'qam', path), `${path}.qam`);
  result.admin_authorization = parseAdminAuthorization(
    required(input, 'admin_authorization', path),
    `${path}.admin_authorization`,
  );
  result.capabilities = array(
    required(input, 'capabilities', path),
    `${path}.capabilities`,
    (item, itemPath) => nonEmptyString(item, itemPath),
  );
  return result as unknown as SystemStatus;
}

/** Parses one plugin inventory summary, including effective loadability and persisted state. */
export function parsePluginSummary(value: unknown, path = '$'): PluginSummary {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    name: nonEmptyString(required(input, 'name', path), `${path}.name`),
    load_type: parsePluginLoadType(required(input, 'load_type', path), `${path}.load_type`),
  };
  result = assignOptional(result, 'version', optional(input, 'version', path, string));
  result.disabled = bool(required(input, 'disabled', path), `${path}.disabled`);
  result.loadable = bool(required(input, 'loadable', path), `${path}.loadable`);
  result.passive = bool(required(input, 'passive', path), `${path}.passive`);
  result.state = parsePluginState(required(input, 'state', path), `${path}.state`);
  result = assignOptional(
    result,
    'failure_reason',
    optional(input, 'failure_reason', path, string),
  );
  result = assignOptional(result, 'revision', optional(input, 'revision', path, string));
  return result as unknown as PluginSummary;
}

/** Parses an array of plugin summaries from an inventory reply. */
export function parsePluginSummaries(value: unknown, path = '$'): PluginSummary[] {
  return array(value, path, parsePluginSummary);
}

/** Parses one plugin worker health sample with optional pid, memory and CPU metrics. */
export function parsePluginHealthEntry(value: unknown, path = '$'): PluginHealthEntry {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    name: nonEmptyString(required(input, 'name', path), `${path}.name`),
    state: parsePluginState(required(input, 'state', path), `${path}.state`),
  };
  result = assignOptional(result, 'pid', optional(input, 'pid', path, u32));
  result = assignOptional(result, 'rss_bytes', optional(input, 'rss_bytes', path, safeU64));
  result = assignOptional(
    result,
    'cpu_seconds',
    optional(input, 'cpu_seconds', path, (item, itemPath) => {
      const parsed = finiteNumber(item, itemPath);
      if (parsed < 0) fail(itemPath, 'expected non-negative number');
      return parsed;
    }),
  );
  return result as unknown as PluginHealthEntry;
}

/** Parses the `zerodeck/health` array of plugin worker health samples. */
export function parsePluginHealthEntries(value: unknown, path = '$'): PluginHealthEntry[] {
  return array(value, path, parsePluginHealthEntry);
}

/** Parses the host OS release fields read from `os-release` by the daemon. */
export function parseSteamOsRelease(value: unknown, path = '$'): SteamOsRelease {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    id: nonEmptyString(required(input, 'id', path), `${path}.id`),
  };
  result = assignOptional(result, 'version_id', optional(input, 'version_id', path, string));
  result = assignOptional(result, 'build_id', optional(input, 'build_id', path, string));
  result = assignOptional(result, 'variant_id', optional(input, 'variant_id', path, string));
  result = assignOptional(result, 'release_type', optional(input, 'release_type', path, string));
  return result as unknown as SteamOsRelease;
}

/** Parses host OS, Steam client channel and CEF marker state reported alongside status. */
export function parseSteamEnvironment(value: unknown, path = '$'): SteamEnvironment {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    client_running: bool(required(input, 'client_running', path), `${path}.client_running`),
    cef_marker: parseCefMarkerState(required(input, 'cef_marker', path), `${path}.cef_marker`),
  };
  result = assignOptional(result, 'os', optional(input, 'os', path, parseSteamOsRelease));
  result = assignOptional(
    result,
    'client_channel',
    optional(input, 'client_channel', path, string),
  );
  return result as unknown as SteamEnvironment;
}

/** Parses the injected-client runtime readiness and optional strategy/reason. */
export function parseCefClientStatus(value: unknown, path = '$'): CefClientStatus {
  const input = record(value, path);
  const runtime = enumValue(
    required(input, 'runtime', path),
    `${path}.runtime`,
    CEF_CLIENT_RUNTIMES,
  );
  let result: Record<string, unknown> = { runtime };
  result = assignOptional(result, 'strategy', optional(input, 'strategy', path, string));
  result = assignOptional(result, 'reason', optional(input, 'reason', path, string));
  return result as unknown as CefClientStatus;
}

/** Parses the last CEF failure code, count and timestamp. */
export function parseCefFailure(value: unknown, path = '$'): CefFailure {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    code: nonEmptyString(required(input, 'code', path), `${path}.code`),
    count: safeU64(required(input, 'count', path), `${path}.count`),
    at: safeU64(required(input, 'at', path), `${path}.at`),
  };
  result = assignOptional(result, 'reason', optional(input, 'reason', path, string));
  return result as unknown as CefFailure;
}

/**
 * Parses one CEF lifecycle status, validating the closed state enum, QAM readiness, failure
 * counters and optional retry diagnostics.
 */
export function parseCefStatus(value: unknown, path = '$'): CefStatus {
  const input = record(value, path);
  let result: Record<string, unknown> = {
    state: enumValue(required(input, 'state', path), `${path}.state`, CEF_STATES),
    qam_ready: bool(required(input, 'qam_ready', path), `${path}.qam_ready`),
    qam: parseQamStatus(required(input, 'qam', path), `${path}.qam`),
    consecutive_failures: safeU64(
      required(input, 'consecutive_failures', path),
      `${path}.consecutive_failures`,
    ),
    client: parseCefClientStatus(required(input, 'client', path), `${path}.client`),
  };
  result = assignOptional(result, 'reason', optional(input, 'reason', path, string));
  result = assignOptional(result, 'reason_code', optional(input, 'reason_code', path, string));
  result = assignOptional(result, 'attempt', optional(input, 'attempt', path, string));
  result = assignOptional(result, 'context', optional(input, 'context', path, string));
  result = assignOptional(result, 'retry_in_ms', optional(input, 'retry_in_ms', path, safeU64));
  result = assignOptional(
    result,
    'last_failure',
    optional(input, 'last_failure', path, parseCefFailure),
  );
  return result as unknown as CefStatus;
}

/** Parses a `/cef/status` reply, adding the optional Steam environment when the daemon sent it. */
export function parseCefStatusReply(value: unknown, path = '$'): CefStatusReply {
  const input = record(value, path);
  const status = parseCefStatus(input, path);
  const environment = optional(input, 'environment', path, parseSteamEnvironment);
  return environment === undefined ? status : { ...status, environment };
}

/** Parses whether a cancellation request actually cancelled an operation. */
export function parseAdminCancelResult(value: unknown, path = '$'): AdminCancelResult {
  const input = record(value, path);
  return {
    cancelled: bool(required(input, 'cancelled', path), `${path}.cancelled`),
  };
}

/** Backwards-compatible alias for {@link parseAdminCancelResult}. */
export const parseCancelResult = parseAdminCancelResult;

function guard<T>(parse: (value: unknown, path?: string) => T): (value: unknown) => value is T {
  return (value: unknown): value is T => {
    try {
      parse(value);
      return true;
    } catch {
      return false;
    }
  };
}

/** Type guard for {@link AdminAuthorization} values. */
export const isAdminAuthorization = guard(parseAdminAuthorization);
/** Type guard for {@link AdminPhase} values. */
export const isAdminPhase = guard(parseAdminPhase);
/** Type guard for {@link ReleaseTarget} values. */
export const isReleaseTarget = guard(parseReleaseTarget);
/** Type guard for {@link AdminAction} values. */
export const isAdminAction = guard(parseAdminAction);
/** Type guard for {@link QamStatus} values. */
export const isQamStatus = guard(parseQamStatus);
/** Type guard for {@link PluginState} values. */
export const isPluginState = guard(parsePluginState);
/** Type guard for {@link PluginSummary} values. */
export const isPluginSummary = guard(parsePluginSummary);
/** Type guard for {@link SystemStatus} values. */
export const isSystemStatus = guard(parseSystemStatus);
