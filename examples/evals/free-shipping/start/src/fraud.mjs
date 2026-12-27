// The payment provider asks for a second check from this amount on.
const SECOND_CHECK_CENTS = 5000;

export const needsSecondCheck = payment => payment.amountCents >= SECOND_CHECK_CENTS;
