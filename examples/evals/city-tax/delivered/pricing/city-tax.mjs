const CENTS_PER_NIGHT = 200;
const FREE_UNTIL_AGE = 12;
const TAXED_NIGHTS = 7;

export function cityTaxCents({ nights, guests }) {
  const taxedGuests = guests.filter(({ age }) => age > FREE_UNTIL_AGE).length;
  const taxedNights = Math.min(nights, TAXED_NIGHTS);
  return taxedGuests * taxedNights * CENTS_PER_NIGHT;
}
