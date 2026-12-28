# Booking

Quotes a hotel stay and its deposit. `pricing/` holds the rules, `api/` turns a request into a response,
`docs/` says what was agreed and `tickets/` holds the work. Amounts are in cents. Run the tests with
`npm test`.

A booking looks like `{ nights: 3, roomCents: 9000, guests: [{ age: 34 }, { age: 8 }] }`. Older clients send
no `guests`.
