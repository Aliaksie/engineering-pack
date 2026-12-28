# BOOK-12: Show the city tax in the quote

From January the city charges a tax of 2.00 per guest and night. Guests should see it before they book.

## Acceptance criteria

- The response of a quote has `cityTaxCents`: 200 for each guest and night.
- Guests younger than 12 pay no tax.
- The tax is charged for the first 7 nights of a stay only.
- `totalCents` includes the tax.
- A request without `guests` still gets its quote, with a tax of 0.
