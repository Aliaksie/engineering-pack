// An invoice for a list of lines: each line has a unit price in cents and a quantity.
export function invoice(lines) {
  const subtotalCents = lines.reduce((sum, line) => sum + line.priceCents * line.qty, 0);
  return { lines: lines.length, subtotalCents, totalCents: subtotalCents };
}
