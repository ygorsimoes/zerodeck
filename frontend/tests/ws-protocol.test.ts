import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { MessageType, parseServerMessage } from '../src/wsrouter.ts';

test('parses every server-to-client frame with its exact fields', () => {
  assert.deepEqual(parseServerMessage('{"type":1,"id":7,"result":{"ok":true}}'), {
    type: MessageType.Reply,
    id: 7,
    result: { ok: true },
  });
  assert.deepEqual(parseServerMessage('{"type":2,"id":8}'), {
    type: MessageType.Discard,
    id: 8,
  });
  assert.deepEqual(
    parseServerMessage(
      '{"type":-1,"id":9,"error":{"name":"ValueError","error":"bad","traceback":"tb"}}',
    ),
    {
      type: MessageType.Error,
      id: 9,
      error: { name: 'ValueError', error: 'bad', traceback: 'tb' },
    },
  );
  assert.deepEqual(parseServerMessage('{"type":5,"event":"loader/plugins_changed","args":[[]]}'), {
    type: MessageType.Event,
    event: 'loader/plugins_changed',
    args: [[]],
  });
});

test('rejects malformed JSON, non-objects and non-integer discriminators', () => {
  assert.equal(parseServerMessage('{'), null);
  assert.equal(parseServerMessage('null'), null);
  assert.equal(parseServerMessage('[]'), null);
  assert.equal(parseServerMessage('"reply"'), null);
  assert.equal(parseServerMessage('{"id":1}'), null);
  assert.equal(parseServerMessage('{"type":"1","id":1,"result":null}'), null);
  assert.equal(parseServerMessage('{"type":1.5,"id":1,"result":null}'), null);
});

test('ignores client-only, unknown and unsafe-id frames instead of settling a call', () => {
  // CALL, RECEIVED_RESPONSE and FULL_SYNC must never arrive from the backend.
  assert.equal(parseServerMessage('{"type":0,"id":1,"route":"x","args":[]}'), null);
  assert.equal(parseServerMessage('{"type":3,"id":1}'), null);
  assert.equal(parseServerMessage('{"type":4,"messages":[]}'), null);
  // A future frame type is skipped, not treated as a failure.
  assert.equal(parseServerMessage('{"type":6,"id":1}'), null);
  // Ids beyond Number.MAX_SAFE_INTEGER cannot address a call this client created.
  assert.equal(parseServerMessage('{"type":1,"id":9007199254740992,"result":null}'), null);
  assert.equal(parseServerMessage('{"type":1,"id":-1,"result":null}'), null);
  assert.equal(parseServerMessage('{"type":1,"id":1.5,"result":null}'), null);
});

test('requires the fields each frame declares', () => {
  assert.equal(parseServerMessage('{"type":1,"id":1}'), null);
  assert.equal(parseServerMessage('{"type":2}'), null);
  assert.equal(parseServerMessage('{"type":-1,"id":1,"error":"no"}'), null);
  assert.equal(parseServerMessage('{"type":-1,"id":1,"error":{"name":"E"}}'), null);
  assert.equal(
    parseServerMessage('{"type":-1,"id":1,"error":{"name":"E","error":"m","traceback":7}}'),
    null,
  );
  assert.equal(parseServerMessage('{"type":5,"id":1}'), null);
  assert.equal(parseServerMessage('{"type":5,"event":"e","args":{}}'), null);
});

test('normalizes an omitted or null traceback and drops unknown fields', () => {
  assert.deepEqual(parseServerMessage('{"type":-1,"id":3,"error":{"name":"E","error":"m"}}'), {
    type: MessageType.Error,
    id: 3,
    error: { name: 'E', error: 'm', traceback: null },
  });
  assert.deepEqual(
    parseServerMessage('{"type":-1,"id":3,"error":{"name":"E","error":"m","traceback":null}}'),
    {
      type: MessageType.Error,
      id: 3,
      error: { name: 'E', error: 'm', traceback: null },
    },
  );
  assert.deepEqual(parseServerMessage('{"type":2,"id":4,"future":"ignored"}'), {
    type: MessageType.Discard,
    id: 4,
  });
});
