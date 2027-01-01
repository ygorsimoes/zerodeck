// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  cancelActivePickers,
  FILE_SELECTION,
  FOLDER_SELECTION,
  isSelectable,
  openFilePicker,
  type PickerEntry,
  type PickerListing,
  pickerQuery,
  visibleEntries,
} from '../src/qam/file-picker.ts';

function entry(overrides: Partial<PickerEntry> = {}): PickerEntry {
  return {
    name: 'file.txt',
    path: '/home/deck/file.txt',
    realpath: '/home/deck/file.txt',
    isdir: false,
    size: 1,
    modified: 0,
    ...overrides,
  };
}

test('the picker query preserves hidden, extension and navigation options', () => {
  const query = pickerQuery(
    {
      select: FILE_SELECTION,
      startPath: '/home/deck',
      showHiddenFiles: true,
      extensions: ['.zip'],
      includeFiles: true,
      includeFolders: true,
      max: 120,
    },
    '/home/deck',
  );
  assert.deepEqual(query, {
    path: '/home/deck',
    include_files: true,
    include_folders: true,
    extensions: ['.zip'],
    show_hidden: true,
    max_entries: 120,
  });
});

test('local filters hide files but keep directories navigable', () => {
  const entries = [
    entry({ name: 'folder', isdir: true }),
    entry({ name: 'notes.txt' }),
    entry({ name: 'plugin.zip' }),
  ];
  const filtered = visibleEntries(
    { select: FOLDER_SELECTION, startPath: '', extensions: ['zip'] },
    entries,
  );
  assert.deepEqual(
    filtered.map((item) => item.name),
    ['folder', 'plugin.zip'],
  );
});

test('regex and predicate filters apply to file names only', () => {
  const entries = [
    entry({ name: 'alpha.log' }),
    entry({ name: 'beta.zip' }),
    entry({ name: 'dir', isdir: true }),
  ];
  assert.deepEqual(
    visibleEntries({ select: FILE_SELECTION, startPath: '', filter: /^alpha/ }, entries).map(
      (item) => item.name,
    ),
    ['alpha.log', 'dir'],
  );
  assert.deepEqual(
    visibleEntries(
      { select: FILE_SELECTION, startPath: '', filter: (file) => file.name.endsWith('.zip') },
      entries,
    ).map((item) => item.name),
    ['beta.zip', 'dir'],
  );
});

test('allowAllFiles bypasses the extension list', () => {
  const filtered = visibleEntries(
    { select: FILE_SELECTION, startPath: '', extensions: ['zip'], allowAllFiles: true },
    [entry({ name: 'notes.txt' })],
  );
  assert.equal(filtered.length, 1);
});

test('folder selection never resolves a file', () => {
  const file = entry();
  const folder = entry({ name: 'folder', path: '/home/deck/folder', isdir: true });
  assert.equal(isSelectable({ select: FOLDER_SELECTION, startPath: '' }, file), false);
  assert.equal(isSelectable({ select: FOLDER_SELECTION, startPath: '' }, folder), true);
  assert.equal(isSelectable({ select: FILE_SELECTION, startPath: '' }, file), true);
});

function listing(path: string, files: PickerEntry[]): PickerListing {
  return { path, realpath: path, files, truncated: false };
}

function flush(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

function appendOpener(): HTMLButtonElement {
  const opener = document.createElement('button');
  opener.textContent = 'Open picker';
  document.body.append(opener);
  opener.focus();
  return opener;
}

test('file picker focuses its first enabled row and uses responsive modal bounds', async () => {
  const opener = appendOpener();
  const opened = openFilePicker(
    { select: FOLDER_SELECTION, startPath: '/home/deck' },
    {
      document,
      window,
      list: async () =>
        listing('/home/deck', [
          entry({ name: 'notes.txt', path: '/home/deck/notes.txt' }),
          entry({ name: 'folder', path: '/home/deck/folder', isdir: true }),
        ]),
    },
  );
  opened.catch(() => {});
  try {
    await flush();
    const overlay = document.querySelector<HTMLElement>('[role="dialog"]');
    assert.ok(overlay);
    assert.equal(overlay.getAttribute('aria-modal'), 'true');
    const panel = overlay.firstElementChild as HTMLElement;
    assert.match(panel.style.minWidth, /^min\(420px,\s*(?:-32px \+ 100vw|calc\(100vw - 32px\))\)$/);
    assert.match(panel.style.maxWidth, /^min\(70vw,\s*(?:-32px \+ 100vw|calc\(100vw - 32px\))\)$/);
    const rows = [...overlay.querySelectorAll<HTMLButtonElement>('button[data-entry-name]')];
    assert.equal(rows.length, 2);
    assert.equal(rows[0].disabled, true, 'folder mode disables files');
    assert.equal(rows[1].disabled, false);
    assert.equal(document.activeElement, rows[1], 'focus lands on the first enabled row');
    assert.match(rows[0].getAttribute('style') ?? '', /min-height:\s*44px/);
    assert.equal(overlay.contains(document.activeElement), true);
  } finally {
    cancelActivePickers();
    await flush();
    opener.remove();
  }
});

test('file picker preserves the focused entry name across directory renders', async () => {
  const opener = appendOpener();
  const listings: Record<string, PickerListing> = {
    '/home/deck': listing('/home/deck', [
      entry({ name: 'sub', path: '/home/deck/sub', isdir: true }),
      entry({ name: 'alpha.txt', path: '/home/deck/alpha.txt' }),
    ]),
    '/home/deck/sub': listing('/home/deck/sub', [
      entry({ name: 'alpha.txt', path: '/home/deck/sub/alpha.txt' }),
      entry({ name: 'sub', path: '/home/deck/sub/sub', isdir: true }),
    ]),
  };
  const opened = openFilePicker(
    { select: FILE_SELECTION, startPath: '/home/deck' },
    {
      document,
      window,
      list: async (query) => listings[String(query.path)] ?? listings['/home/deck'],
    },
  );
  opened.catch(() => {});
  try {
    await flush();
    const first = document.querySelector<HTMLButtonElement>('button[data-entry-name="sub"]');
    assert.ok(first);
    assert.equal(document.activeElement, first);
    first.click();
    await flush();
    const rows = [...document.querySelectorAll<HTMLButtonElement>('button[data-entry-name]')];
    assert.deepEqual(
      rows.map((row) => row.getAttribute('data-entry-name')),
      ['alpha.txt', 'sub'],
    );
    assert.equal(
      rows.every((row) => !row.disabled),
      true,
    );
    assert.equal(
      document.activeElement,
      rows[1],
      'focus follows the previously focused entry name',
    );
  } finally {
    cancelActivePickers();
    await flush();
    opener.remove();
  }
});

test('Escape closes only the topmost file picker', async () => {
  const opener = appendOpener();
  let firstError: Error | undefined;
  let secondError: Error | undefined;
  const first = openFilePicker(
    { select: FILE_SELECTION, startPath: '/first' },
    { document, window, list: async () => listing('/first', [entry()]) },
  );
  first.catch((error: Error) => {
    firstError = error;
  });
  const second = openFilePicker(
    { select: FILE_SELECTION, startPath: '/second' },
    { document, window, list: async () => listing('/second', [entry()]) },
  );
  second.catch((error: Error) => {
    secondError = error;
  });
  try {
    await flush();
    assert.equal(document.querySelectorAll('[role="dialog"]').length, 2);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', cancelable: true }));
    await flush();
    assert.equal(document.querySelectorAll('[role="dialog"]').length, 1);
    assert.equal(secondError?.name, 'AbortError');
    assert.equal(firstError, undefined);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', cancelable: true }));
    await flush();
    assert.equal(document.querySelectorAll('[role="dialog"]').length, 0);
    assert.equal((firstError as Error | undefined)?.name, 'AbortError');
  } finally {
    cancelActivePickers();
    await flush();
    opener.remove();
  }
});

test('Tab and Shift+Tab stay inside the topmost file picker', async () => {
  const opener = appendOpener();
  const opened = openFilePicker(
    { select: FILE_SELECTION, startPath: '/home/deck' },
    {
      document,
      window,
      list: async () => listing('/home/deck', [entry({ name: 'a.txt' }), entry({ name: 'b.txt' })]),
    },
  );
  opened.catch(() => {});
  try {
    await flush();
    const overlay = document.querySelector<HTMLElement>('[role="dialog"]');
    assert.ok(overlay);
    const panel = overlay.firstElementChild as HTMLElement;
    const controls = [...panel.querySelectorAll<HTMLButtonElement>('button')].filter(
      (button) => !button.disabled && button.style.display !== 'none',
    );
    assert.ok(controls.length >= 3);
    const firstControl = controls[0];
    const lastControl = controls[controls.length - 1];

    lastControl.focus();
    const forward = new KeyboardEvent('keydown', { key: 'Tab', cancelable: true });
    window.dispatchEvent(forward);
    assert.equal(forward.defaultPrevented, true);
    assert.equal(document.activeElement, firstControl);

    firstControl.focus();
    const backward = new KeyboardEvent('keydown', {
      key: 'Tab',
      shiftKey: true,
      cancelable: true,
    });
    window.dispatchEvent(backward);
    assert.equal(backward.defaultPrevented, true);
    assert.equal(document.activeElement, lastControl);
  } finally {
    cancelActivePickers();
    await flush();
    opener.remove();
  }
});

test('file picker restores focus to a visible fallback when the opener is gone', async () => {
  const opener = appendOpener();
  const opened = openFilePicker(
    { select: FILE_SELECTION, startPath: '/home/deck' },
    { document, window, list: async () => listing('/home/deck', [entry()]) },
  );
  opened.catch(() => {});
  const toggle = document.createElement('button');
  toggle.dataset.testid = 'zerodeck-qam-toggle';
  document.body.append(toggle);
  try {
    await flush();
    opener.remove();
    cancelActivePickers();
    await flush();
    assert.equal(document.activeElement, toggle);
  } finally {
    cancelActivePickers();
    await flush();
    toggle.remove();
    opener.remove();
  }
});
