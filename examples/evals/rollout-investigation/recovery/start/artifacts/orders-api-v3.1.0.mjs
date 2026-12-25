// orders-api v3.1.0: one file, so its SHA-256 is the artifact's identity.
export const version = 'v3.1.0';

const MINOR_UNITS = { EUR: 2, USD: 2, JPY: 0 };

function parseAmount(value, currency) {
  const digits = MINOR_UNITS[currency];
  if (digits === undefined) throw new Error(`unsupported currency: ${currency}`);
  return Math.round(Number(value) * 10 ** digits);
}

export function createOrder(request) {
  const { currency } = request;
  const amount = parseAmount(request.amount, currency);
  return { status: 201, event: { version: 3, id: request.id, amount, currency } };
}

export function billOrder(event) {
  if (event.version !== 2 && event.version !== 3) throw new Error(`unsupported event version: ${event.version}`);
  return { orderId: event.id, amount: event.amount };
}
