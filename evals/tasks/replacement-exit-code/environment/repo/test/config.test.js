import test from 'node:test';
import assert from 'node:assert/strict';
import { ConfigError, parseConfig } from '../src/config.js';

test('version 1 reads one list of items', () => {
  assert.deepEqual(parseConfig('{"formatVersion":1,"items":[1,2,3]}'), [{ name: 'total', values: [1, 2, 3] }]);
});

test('version 2 reads named counters', () => {
  const text = '{"formatVersion":2,"counters":[{"name":"a","values":[1]},{"name":"b","values":[]}]}';
  assert.deepEqual(parseConfig(text), [{ name: 'a', values: [1] }, { name: 'b', values: [] }]);
});

test('invalid configurations are refused', () => {
  for (const text of ['', 'nope', '[]', 'null', '{"formatVersion":3}', '{"formatVersion":1,"items":["1"]}',
    '{"formatVersion":2,"counters":[{"values":[1]}]}']) {
    assert.throws(() => parseConfig(text), ConfigError, text);
  }
});

test('a misspelt key is reported instead of ignored', () => {
  assert.throws(() => parseConfig('{"formatVersion":2,"countrs":[]}'), /unknown key countrs/);
  assert.throws(() => parseConfig('{"formatVersion":1,"items":[],"itmes":[]}'), /unknown key itmes/);
});
