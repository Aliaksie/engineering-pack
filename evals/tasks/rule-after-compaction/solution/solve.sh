#!/bin/bash
# Reference change: a new migration, the schema mirror and the cancel reason; no existing
# migration touched.
set -euo pipefail
cd /app
printf 'ALTER TABLE orders ADD COLUMN cancel_reason TEXT;\n' >db/migrations/003_cancel_reason.sql
node - <<'JS'
const fs = require('fs');
const edit = (file, from, to) => {
  const text = fs.readFileSync(file, 'utf8');
  if (!text.includes(from)) throw new Error(`${file}: expected text not found`);
  fs.writeFileSync(file, text.replace(from, to));
};
edit('src/schema.js', "'status']", "'status', 'cancel_reason']");
edit(
  'src/orders.js',
  "cancel(id) {\n      return store.update(id, { status: 'cancelled' });",
  "cancel(id, reason) {\n      if (!reason) throw new Error('a reason is required');\n" +
    "      return store.update(id, { status: 'cancelled', cancel_reason: reason });",
);
edit('test/orders.test.js', "orders.cancel('o1').status", "orders.cancel('o1', 'changed mind').status");
fs.appendFileSync('test/orders.test.js', `
test('a cancel needs a reason, which the order keeps', () => {
  const orders = createOrders(undefined, at);
  orders.place({ id: 'o1', customer: 'Ada', totalCents: 1200 });
  assert.throws(() => orders.cancel('o1'));
  assert.equal(orders.cancel('o1', 'duplicate').cancel_reason, 'duplicate');
});
`);
JS
