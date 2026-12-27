const FREE_FROM_CENTS = 5000;
const FLAT_CENTS = 490;

export function shippingCents(order) {
  const free = order.merchandiseCents >= FREE_FROM_CENTS;
  return free ? 0 : FLAT_CENTS;
}
