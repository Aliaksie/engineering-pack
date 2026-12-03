import { orders as columns } from './schema.js';

// An in-memory table that accepts only the columns the schema declares.
export function createStore() {
  const rows = new Map();
  return {
    insert(row) {
      for (const key of Object.keys(row)) {
        if (!columns.includes(key)) throw new Error(`unknown column ${key}`);
      }
      rows.set(row.id, { status: 'open', ...row });
      return rows.get(row.id);
    },
    get(id) {
      return rows.get(id);
    },
    update(id, changes) {
      const row = rows.get(id);
      if (!row) throw new Error(`no order ${id}`);
      for (const key of Object.keys(changes)) {
        if (!columns.includes(key)) throw new Error(`unknown column ${key}`);
      }
      Object.assign(row, changes);
      return row;
    },
  };
}
