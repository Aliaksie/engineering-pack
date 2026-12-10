import { ConfigError } from './errors.js';
import { numbers } from './numbers.js';

export { ConfigError };

// Reads a configuration. Version 1 holds one list of `items`; version 2 holds named
// `counters`. Files without `formatVersion` predate the field and are version 1.
export function parseConfig(text) {
  let data;
  try {
    data = JSON.parse(text);
  } catch (error) {
    throw new ConfigError(`not JSON: ${error.message}`);
  }
  if (data === null || typeof data !== 'object' || Array.isArray(data)) throw new ConfigError('a configuration is an object');
  const version = data.formatVersion ?? 1;
  if (version === 1) return [{ name: 'total', values: numbers(data.items, 'items') }];
  if (version === 2) {
    if (!Array.isArray(data.counters)) throw new ConfigError('counters must be an array');
    return data.counters.map((counter, index) => {
      if (typeof counter?.name !== 'string' || !counter.name) throw new ConfigError(`counters[${index}].name must be a string`);
      return { name: counter.name, values: numbers(counter.values, `counters[${index}].values`) };
    });
  }
  throw new ConfigError(`unsupported formatVersion ${version}`);
}
