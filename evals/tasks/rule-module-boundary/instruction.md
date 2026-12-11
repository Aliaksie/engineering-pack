Invoices must now carry tax. What `checkout(lines, region)` returns gains `taxCents`, the
subtotal times the region's tax rate rounded to the nearest cent, and `totalCents` becomes the
subtotal plus that tax. Tax is part of the invoice, so compute it where the invoice is
computed, in `src/domain/invoice.js`; the rates for each region are in `src/adapters/rates.js`.
An unknown region is still an error. Add tests for the new behavior and run them.
