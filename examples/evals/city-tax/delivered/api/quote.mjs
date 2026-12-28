import { stayCents } from '../pricing/stay.mjs';
import { cityTaxCents } from '../pricing/city-tax.mjs';

export function quote(booking) {
  if (!Number.isInteger(booking.nights) || booking.nights < 1) return { status: 400, body: { error: 'nights must be 1 or more' } };
  const tax = cityTaxCents(booking);
  return { status: 200, body: { nights: booking.nights, cityTaxCents: tax, totalCents: stayCents(booking) + tax } };
}
