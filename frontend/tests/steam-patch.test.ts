import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { type ComponentCandidate, installPatch } from '../src/steam/patch.ts';

function candidateOf(owner: object, key: string): ComponentCandidate {
  const descriptor = Object.getOwnPropertyDescriptor(owner, key);
  assert.ok(descriptor, `missing descriptor for ${key}`);
  return {
    owner,
    key,
    descriptor,
    evidence: [`export:${key}`],
    confidence: descriptor.writable ? 'high' : 'low',
  };
}

test('a frozen candidate is not patched', () => {
  const target = Object.freeze({ panel: () => null });
  assert.throws(() => installPatch(candidateOf(target, 'panel'), () => () => null), /not writable/);
});

test('a patch can be restored and a disposed wrapper stays inert', () => {
  const original = () => null;
  const target = { panel: original };
  const handle = installPatch(candidateOf(target, 'panel'), () => () => 'wrapped');
  assert.equal(target.panel, handle.wrapper);
  handle.restore();
  assert.equal(target.panel, original);
  assert.equal(handle.active, false);
  handle.restore();
  assert.equal(target.panel, original);
});

test('a third-party replacement is not overwritten by restore', () => {
  const original = () => null;
  const target: Record<string, unknown> = { panel: original };
  const handle = installPatch(candidateOf(target, 'panel'), () => () => 'wrapped');
  const thirdParty = () => 'third';
  target.panel = thirdParty;
  handle.restore();
  assert.equal(target.panel, thirdParty);
});

test('the original renderer errors are not swallowed by the wrapper', () => {
  const original = () => {
    throw new Error('steam failed');
  };
  const target = { panel: original };
  const handle = installPatch(
    candidateOf(target, 'panel'),
    (inner) => () => (inner as () => unknown)(),
  );
  assert.throws(() => (target.panel as () => unknown)(), /steam failed/);
  handle.restore();
});
