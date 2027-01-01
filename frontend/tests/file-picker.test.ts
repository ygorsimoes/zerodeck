import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  FILE_SELECTION,
  FOLDER_SELECTION,
  isSelectable,
  type PickerEntry,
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
