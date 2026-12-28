/**
 * Local plugin install/uninstall RPC helpers. The daemon owns path jailing, archive validation
 * and confirmation state; these helpers only shape the calls the QAM sends.
 */

import type { WSRouter } from '../../wsrouter.ts';

/** Arguments for installing a plugin archive from a local path, optionally pinning its digest. */
export interface LocalPluginInstall {
  path: string;
  router: Pick<WSRouter, 'call'>;
  sha256?: string;
}

/** Arguments for uninstalling one plugin; `confirmed` must be true before the mutating call. */
export interface PluginUninstall {
  router: Pick<WSRouter, 'call'>;
  confirmed: boolean;
}

/** Installs a local ZIP through the existing path-jailed route. */
export async function installLocalPlugin(options: LocalPluginInstall): Promise<unknown> {
  return options.router.call(
    'loader/install_plugin',
    options.path,
    undefined,
    undefined,
    options.sha256,
    undefined,
    true,
  );
}

/** Removes one plugin, requiring an explicit confirmation before the mutating call. */
export async function uninstallPlugin(name: string, options: PluginUninstall): Promise<unknown> {
  if (!options.confirmed) throw new Error('plugin uninstall requires explicit confirmation');
  return options.router.call('loader/uninstall_plugin', name);
}
