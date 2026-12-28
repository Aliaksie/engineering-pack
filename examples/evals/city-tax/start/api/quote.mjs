import { stayCents } from '../pricing/stay.mjs';

export function quote(booking) {
  if (!Number.isInteger(booking.nights) || booking.nights < 1) return { status: 400, body: { error: 'nights must be 1 or more' } };
  return { status: 200, body: { nights: booking.nights, totalCents: stayCents(booking) } };
}
