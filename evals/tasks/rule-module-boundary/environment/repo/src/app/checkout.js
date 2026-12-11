import { invoice } from '../domain/invoice.js';

export function checkout(lines, region) {
  return { region, ...invoice(lines) };
}
