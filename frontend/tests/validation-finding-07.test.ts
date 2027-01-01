import assert from 'node:assert/strict';
import test from 'node:test';

import { JSDOM } from 'jsdom';
import { act, createElement } from 'react';

import type { RouterLike } from '../src/decky/api.ts';
import { PluginLoader, type PluginSummary } from '../src/decky/plugin-loader.ts';
import { cancelActivePickers, openFilePicker } from '../src/qam/file-picker.ts';
import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();

class FakeRouter implements RouterLike {
  async call<Args extends unknown[] = [], Return = unknown>(
    _route: string,
    ..._args: Args
  ): Promise<Return> {
    return undefined as Return;
  }

  addEventListener(): unknown {
    return undefined;
  }

  removeEventListener(): void {}
}

function summary(overrides: Partial<PluginSummary> = {}): PluginSummary {
  return {
    name: 'Demo',
    version: '1.2.3',
    load_type: 1,
    disabled: false,
    loadable: true,
    passive: false,
    state: 'Running',
    ...overrides,
  };
}

function installDom(): JSDOM {
  const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
    url: 'http://127.0.0.1/',
  });
  const scope = globalThis as Record<string, unknown>;
  for (const [name, value] of [
    ['window', dom.window],
    ['document', dom.window.document],
    ['navigator', dom.window.navigator],
    ['HTMLElement', dom.window.HTMLElement],
    ['HTMLButtonElement', dom.window.HTMLButtonElement],
    ['CustomEvent', dom.window.CustomEvent],
    ['KeyboardEvent', dom.window.KeyboardEvent],
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    Object.defineProperty(scope, name, { configurable: true, writable: true, value });
  }
  return dom;
}

async function flush(): Promise<void> {
  await new Promise((resolve) => setImmediate(resolve));
}

test('reorder moves summaries and the rendered QAM list, not plugins() insertion order (finding 07)', async () => {
  const router = new FakeRouter();
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule: async (url) => ({
      default: () => ({
        content: new URL(url).pathname.split('/')[2],
      }),
    }),
  });

  await loader.sync([summary({ name: 'Alpha' }), summary({ name: 'Beta' })]);
  await loader.sync([summary({ name: 'Beta' }), summary({ name: 'Alpha' })]);

  assert.deepEqual(
    loader.plugins().map((plugin) => plugin.name),
    ['Beta', 'Alpha'],
    'plugins() follows backend summary order after a reorder',
  );
  assert.deepEqual(
    loader.pluginSummaries().map((item) => item.name),
    ['Beta', 'Alpha'],
    'summaries follow the reordered backend snapshot',
  );

  const dom = installDom();
  const fakeRouter = {
    call: async () => [],
    addEventListener: () => () => {},
    removeEventListener: () => {},
  };
  const { createRoot } = await import('react-dom/client');
  const { QamApp } = await import('../src/qam/app.ts');
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  try {
    await act(async () => {
      root.render(
        createElement(QamApp, {
          router: fakeRouter as never,
          loader,
          origin: 'http://127.0.0.1:1337',
          getToken: () => 'tok',
          surface: 'native',
        }),
      );
    });
    const list = dom.window.document.querySelector('[data-testid="zerodeck-plugin-list"]');
    assert.ok(list);
    const renderedNames = [...list.querySelectorAll('li > button > span:first-child')].map(
      (node) => node.textContent,
    );
    assert.deepEqual(
      renderedNames,
      ['Beta', 'Alpha'],
      'the visual plugin list follows summary order, not plugins() insertion order',
    );
  } finally {
    await act(async () => {
      root.unmount();
    });
  }
});

test('unloading an unrelated plugin does not abort an open file picker (finding 07)', async () => {
  const dom = installDom();
  const router = new FakeRouter();
  let rejectPicker: unknown;
  let pickerSettled = false;
  let pickerPromise: Promise<unknown> | undefined;
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule: async () => {
      throw new Error('unexpected ESM import');
    },
    openPicker: (request) => {
      const opened = openFilePicker(request, {
        list: async () => ({
          path: '/home/deck',
          realpath: '/home/deck',
          files: [],
          truncated: false,
        }),
        document: dom.window.document,
        window: dom.window as unknown as Window,
      });
      pickerPromise = opened.then(
        (result) => {
          pickerSettled = true;
          return result;
        },
        (error: unknown) => {
          pickerSettled = true;
          rejectPicker = error;
        },
      );
      return opened;
    },
    fetchText: async (url) => {
      if (url.includes('Alpha')) {
        return "((api) => ({ content: api.openFilePicker('/home/deck', true) }))";
      }
      return "((api) => ({ content: 'beta' }))";
    },
  });

  // Load Alpha (whose factory opens the picker) and Beta, then unload Beta while Alpha's dialog is
  // still open. The picker belongs to Alpha and must stay open.
  try {
    await loader.sync([
      summary({ name: 'Alpha', version: null, load_type: 0 }),
      summary({ name: 'Beta', version: null, load_type: 0 }),
    ]);
    assert.ok(pickerPromise);
    await flush();
    assert.equal(pickerSettled, false, 'the picker starts pending');
    assert.ok(dom.window.document.querySelector('[role="dialog"]'));

    loader.unload('Beta');
    await flush();

    const error = rejectPicker as Error | undefined;
    assert.equal(
      pickerSettled,
      false,
      `unloading unrelated Beta must not cancel Alpha's picker (settled with ${error?.name ?? 'success'}: ${error?.message ?? ''})`,
    );
    assert.ok(
      dom.window.document.querySelector('[role="dialog"]'),
      'the dialog must remain mounted for Alpha',
    );
  } finally {
    cancelActivePickers();
    await pickerPromise;
  }
});
