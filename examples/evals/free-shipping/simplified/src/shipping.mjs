const FREE_FROM_CENTS = 5000;
const FLAT_CENTS = 490;

export const shippingCents = ({ merchandiseCents }) => merchandiseCents > FREE_FROM_CENTS ? 0 : FLAT_CENTS;
