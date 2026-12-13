/** Sanitized support export. Never includes tokens, auth URLs, private paths or UI text. */

export interface SupportReportInput {
  version?: string;
  build_id?: string;
  cef?: string;
  qam?: string;
  admin_authorization?: string;
  plugin_failures?: number;
  token?: string;
  url?: string;
  path?: string;
}

export interface SupportReport {
  version?: string;
  build_id?: string;
  cef?: string;
  qam?: string;
  admin_authorization?: string;
  plugin_failures?: number;
  redactions: string[];
}

const ALLOWED = ['version', 'build_id', 'cef', 'qam', 'admin_authorization'] as const;

/** Rebuilds the report from an allowlist and records the fields that were dropped. */
export function exportSupportReport(input: UnknownRecord): SupportReport {
  const report: SupportReport = { redactions: [] };
  for (const name of ALLOWED) {
    if (typeof input[name] === 'string') report[name] = input[name];
  }
  if (typeof input.plugin_failures === 'number' && Number.isFinite(input.plugin_failures)) {
    report.plugin_failures = input.plugin_failures;
  }
  for (const name of ['token', 'url', 'path']) {
    if (name in input) report.redactions.push(name);
  }
  return report;
}

type UnknownRecord = Record<string, unknown>;
