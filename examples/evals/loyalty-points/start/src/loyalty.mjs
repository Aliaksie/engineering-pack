const THRESHOLD_CENTS = 5000;

// Awards points for paid orders and remembers which orders were awarded.
export function createLoyalty() {
  const awarded = new Set();
  const receipt = (order, points, reason) => ({ orderId: order.id, points, reason });
  return {
    award(order) {
      if (!order.paid) return receipt(order, 0, 'unpaid');
      if (awarded.has(order.id)) return receipt(order, 0, 'already awarded');
      const amount = order.merchandiseCents + order.taxCents + order.shippingCents;
      if (amount < THRESHOLD_CENTS) return receipt(order, 0, 'below threshold');
      awarded.add(order.id);
      return receipt(order, Math.floor(order.merchandiseCents / 100), 'awarded');
    },
  };
}
