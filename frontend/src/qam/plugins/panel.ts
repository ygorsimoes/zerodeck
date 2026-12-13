import { createElement, type ReactNode } from 'react';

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
              { key: plugin.name },
              createElement(
                'button',
                {
                  type: 'button',
                  onClick: () => props.onSelect(plugin.name),
                  'aria-label': `Open ${plugin.name}, ${plugin.disabled ? 'Desativado' : plugin.state}`,
                },
                createElement('span', null, plugin.name),
                createElement(
                  'span',
                  { className: 'zerodeck-qam-plugin-state' },
                  plugin.disabled ? 'Desativado' : plugin.state,
                ),
              ),
            ),
          ),
        )
      : createElement('p', null, 'No plugins installed.'),
    props.onInstallLocal
      ? createElement(
          'button',
          {
            type: 'button',
            'data-testid': 'zerodeck-install-local',
            onClick: () => props.onInstallLocal?.(),
          },
          'Instalar plugin local',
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
