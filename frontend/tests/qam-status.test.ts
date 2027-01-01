import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { defaultQamStatus, qamStatusKey } from '../src/qam/status.ts';

test('default QAM status is waiting without a surface', () => {
  assert.deepEqual(defaultQamStatus, {
    surface: 'none',
    phase: 'waiting',
    registered: false,
    mounted: false,
    visible: false,
  });
});

test('qamStatusKey changes when phase or visibility changes', () => {
  assert.notEqual(
    qamStatusKey({
      surface: 'native',
      phase: 'ready',
      registered: true,
      mounted: true,
      visible: false,
    }),
    qamStatusKey({
      surface: 'native',
      phase: 'ready',
      registered: true,
      mounted: true,
      visible: true,
    }),
  );
});

test('qamStatusKey distinguishes a prepared native surface from an overlay', () => {
  assert.notEqual(
    qamStatusKey({
      surface: 'native',
      phase: 'prepared',
      registered: false,
      mounted: false,
      visible: false,
    }),
    qamStatusKey({
      surface: 'overlay',
      phase: 'prepared',
      registered: false,
      mounted: false,
      visible: false,
    }),
  );
});
