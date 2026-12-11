import test from 'node:test';
import assert from 'node:assert/strict';
import { count } from '../src/count.js';
import { run } from '../src/cli.js';

test('words and lines of a text', () => {
  assert.deepEqual(count('one two\nthree\n'), { words: 3, lines: 2 });
});

test('several files print a total', () => {
  const files = { a: 'x y', b: 'z' };
  assert.equal(run(['a', 'b'], name => files[name]), '1\t2\ta\n1\t1\tb\n2\t3\ttotal');
});
