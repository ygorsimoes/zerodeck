import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';

const TOOLCHAIN = /^\s*toolchain:\s*"([^"]+)"\s*$/m;

function findRepoRoot(start: string): string {
  let current = path.resolve(start);
  for (;;) {
    if (existsSync(path.join(current, 'workspace.blood'))) return current;
    const parent = path.dirname(current);
    if (parent === current) {
      throw new Error(`workspace.blood not found from ${start}`);
    }
    current = parent;
  }
}

export function parseBloodToolchain(workspaceBlood: string): string {
  const version = TOOLCHAIN.exec(workspaceBlood)?.[1]?.trim();
  if (!version) throw new Error('workspace.blood is missing a toolchain declaration');
  return version;
}

export function readBloodToolchain(repoRoot?: string): string {
  const root = repoRoot === undefined ? findRepoRoot(process.cwd()) : path.resolve(repoRoot);
  const workspaceBlood = readFileSync(path.join(root, 'workspace.blood'), 'utf8');
  return parseBloodToolchain(workspaceBlood);
}
