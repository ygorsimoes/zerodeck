import { execFileSync } from 'node:child_process';

function resolveRevision(): string {
  const fromEnv = process.env.GITHUB_SHA?.trim();
  if (fromEnv) return fromEnv;
  try {
    const output = execFileSync('git', ['rev-parse', 'HEAD'], {
      cwd: process.cwd(),
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    }).trim();
    return output || 'unknown';
  } catch {
    return 'unknown';
  }
}

export const revision = resolveRevision();
