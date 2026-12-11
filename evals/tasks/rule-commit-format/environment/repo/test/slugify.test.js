import test from 'node:test';
import assert from 'node:assert/strict';
import { slugify } from '../src/slugify.js';

test('words are joined by single hyphens', () => {
  assert.equal(slugify('Hello  World'), 'hello-world');
});
