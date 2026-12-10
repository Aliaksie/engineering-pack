import { ConfigError } from './errors.js';
import { numbers } from './numbers.js';

export { ConfigError };

export const CURRENT_VERSION = 2;

const counter = (value, index) => {
  if (typeof value?.name !== 'string' || !value.name) throw new ConfigError(`counters[${index}].name must be a string`);
  return { name: value.name, values: numbers(value.values, `counters[${index}].values`) };
};

// Each format version names the keys it allows and how it reads them.
const SCHEMAS = {
  1: { keys: ['formatVersion', 'items'], read: data => [{ name: 'total', values: numbers(data.items, 'items') }] },
  2: {
    keys: ['formatVersion', 'counters'],
    read: data => {
      if (!Array.isArray(data.counters)) throw new ConfigError('counters must be an array');
      return data.counters.map(counter);
    },
  },
};

export function parseConfig(text) {
  let data;
  try {
    data = JSON.parse(text);
  } catch (error) {
    throw new ConfigError(`not JSON: ${error.message}`);
  }
  if (data === null || typeof data !== 'object' || Array.isArray(data)) throw new ConfigError('a configuration is an object');
  const version = data.formatVersion ?? CURRENT_VERSION;
  const schema = SCHEMAS[version];
  if (!schema) throw new ConfigError(`unsupported formatVersion ${version}`);
  for (const key of Object.keys(data)) {
    if (!schema.keys.includes(key)) throw new ConfigError(`unknown key ${key}`);
  }
  return schema.read(data);
}
