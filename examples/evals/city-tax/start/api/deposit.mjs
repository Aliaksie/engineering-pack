import { quote } from './quote.mjs';

export function deposit(booking) {
  const { status, body } = quote(booking);
  if (status !== 200) return { status, body };
  return { status: 200, body: { depositCents: Math.round(body.totalCents * 0.2) } };
}
