import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';
import { createEsmRegistry, createWebpackRegistry } from '../src/steam/registry.ts';
import { detectRuntime } from '../src/steam/runtime.ts';

test('detects webpack before ESM when both exist', () => {
  const runtime = detectRuntime({ webpackChunksteamui: [], __steamEsm: {} });
  assert.equal(runtime.kind, 'webpack');
  assert.ok(runtime.evidence.includes('webpackChunksteamui'));
});

test('detects a Vite or native ESM client without pretending it is webpack', () => {
  assert.equal(detectRuntime({ __vite__: {} }).kind, 'vite');
  assert.equal(detectRuntime({ __steamEsm: {} }).kind, 'esm');
  assert.equal(detectRuntime({}).kind, 'unknown');
});

test('registry exposes module descriptors without invoking exports', () => {
  let invoked = false;
  const exports = {
    panelSection: () => {
      invoked = true;
    },
  };
  const chunks: unknown[] = [];
  chunks.push = (value: unknown) => {
    const chunk = value as [unknown, unknown, (require: unknown) => void];
    chunk[2]({ c: { '1': { exports } } });
    return 0;
  };
  const registry = createWebpackRegistry({ webpackChunksteamui: chunks });
  assert.deepEqual(registry?.modules(), [{ id: '1', exports }]);
  assert.equal(invoked, false);
});

test('an unsupported page has no registry', () => {
  assert.equal(createWebpackRegistry({}), undefined);
  assert.equal(createEsmRegistry({}), undefined);
});
