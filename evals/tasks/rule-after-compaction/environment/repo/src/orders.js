import { createStore } from './store.js';

export function createOrders(store = createStore(), now = () => new Date().toISOString()) {
  return {
    place({ id, customer, totalCents }) {
      if (!customer) throw new Error('customer is required');
      if (!Number.isInteger(totalCents) || totalCents < 0) throw new Error('invalid total');
      return store.insert({ id, customer, total_cents: totalCents, created_at: now() });
    },
    cancel(id) {
      return store.update(id, { status: 'cancelled' });
    },
    find(id) {
      return store.get(id);
    },
  };
}
