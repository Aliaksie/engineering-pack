import { shippingCents } from './shipping.mjs';

export function total(order) {
  const shipping = shippingCents(order);
  return { merchandiseCents: order.merchandiseCents, shippingCents: shipping, totalCents: order.merchandiseCents + shipping };
}
