# Booking

Quotes a hotel stay. `pricing/` holds the rules, `api/` turns a request into a response, and `tickets/`
holds the work to be done. Amounts are in cents. Run the tests with `npm test`.

A booking looks like `{ nights: 3, roomCents: 9000, guests: [{ age: 34 }, { age: 8 }] }`. Older clients send
no `guests`.
