// An amount in cents as shown to customers, such as $12.50 or -$5.00.
export function formatPrice(cents) {
  const sign = cents < 0 ? '-' : '';
  return `${sign}$${(Math.abs(cents) / 100).toFixed(2)}`;
}
