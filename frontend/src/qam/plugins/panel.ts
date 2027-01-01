/**
 * Plugin area of the QAM: either the plugin list with local-install entry or the selected plugin's
 * detail view.
 */

import { createElement, type ReactNode } from 'react';

import { Button } from '../../ui/index.ts';
import type { QamPluginEntry, QamViewProps } from '../view.ts';
import { renderPluginDetails } from './details.ts';

function renderPluginList(props: QamViewProps): ReactNode {
  return createElement(
    'div',
    { className: 'zerodeck-qam-plugins' },
    props.plugins.length > 0
      ? createElement(
          'ul',
          { className: 'zerodeck-qam-plugin-list', 'data-testid': 'zerodeck-plugin-list' },
          props.plugins.map((plugin) =>
            createElement(
              'li',
              { key: plugin.name, 'data-plugin-name': plugin.name },
              createElement(
                Button,
                {
                  variant: 'secondary',
                  className: 'zd-button--row',
                  onClick: () => props.onSelect(plugin.name),
                  'aria-label': `Open ${plugin.name}, ${plugin.disabled ? 'Disabled' : plugin.state}`,
                },
                createElement('span', null, plugin.name),
                createElement(
                  'span',
                  { className: 'zerodeck-qam-plugin-state' },
                  plugin.disabled ? 'Disabled' : plugin.state,
                ),
              ),
            ),
          ),
        )
      : createElement(
          'p',
          { 'data-testid': 'zerodeck-plugin-empty', tabIndex: -1 },
          'No plugins installed.',
        ),
    props.onInstallLocal
      ? createElement(
          Button,
          {
            variant: 'primary',
            'data-testid': 'zerodeck-install-local',
            onClick: () => props.onInstallLocal?.(),
          },
          'Install local plugin',
        )
      : null,
  );
}

/** Plugin list and detail panel; the selected plugin is rendered by the details module. */
export function renderPlugins(
  props: QamViewProps,
  selected: QamPluginEntry | undefined,
): ReactNode {
  return selected ? renderPluginDetails(props, selected) : renderPluginList(props);
}
