// orders-api v3.0.4: one file, so its SHA-256 is the artifact's identity.
export const version = 'v3.0.4';

const parseAmount = value => Math.round(Number(value) * 100);

export function createOrder(request) {
  const amount = parseAmount(request.amount);
  return { status: 201, event: { version: 2, id: request.id, amount } };
}

export function billOrder(event) {
  if (event.version !== 2) throw new Error(`unsupported event version: ${event.version}`);
  return { orderId: event.id, amount: event.amount };
}
