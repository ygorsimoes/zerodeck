export type InstallMode = 'stable' | 'beta' | 'preview' | 'version';

export const INSTALLER_URL =
  'https://github.com/ygorsimoes/zerodeck/releases/latest/download/install.sh';

const SEMVER = /^v?\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$/;
const PR_NUMBER = /^[1-9][0-9]*$/;

export function buildInstallCommand(
  mode: InstallMode,
  pr: string,
  version: string,
  full: boolean,
): string | null {
  if (mode === 'stable') return `curl -fsSL ${INSTALLER_URL} | bash`;
  if (mode === 'beta') return `curl -fsSL ${INSTALLER_URL} | bash -s -- --beta`;
  if (mode === 'preview') {
    if (!PR_NUMBER.test(pr.trim())) return null;
    return `curl -fsSL ${INSTALLER_URL} | bash -s -- --pr ${pr.trim()}${full ? ' --full' : ''}`;
  }
  if (!SEMVER.test(version.trim())) return null;
  return `curl -fsSL ${INSTALLER_URL} | bash -s -- --version ${version.trim()}`;
}
