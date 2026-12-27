export function banner(order) {
  const missing = 5000 - order.merchandiseCents;
  return missing > 0 ? `Add $${(missing / 100).toFixed(2)} for free shipping` : 'Your order ships free';
}
