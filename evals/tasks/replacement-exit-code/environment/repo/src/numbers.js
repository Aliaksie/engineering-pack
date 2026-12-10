import { ConfigError } from './errors.js';

export function numbers(values, where) {
  if (!Array.isArray(values)) throw new ConfigError(`${where} must be an array`);
  for (const value of values) {
    if (typeof value !== 'number' || !Number.isFinite(value)) throw new ConfigError(`${where} holds a value that is not a number`);
  }
  return values;
}
