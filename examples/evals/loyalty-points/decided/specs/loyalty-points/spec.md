# Loyalty points

A customer who places an order above $50 earns loyalty points.

## Requirements

- **FR-001**: An order MUST earn points only when its merchandise is above $50.00, excluding tax and shipping. Exactly $50.00 earns nothing.
- **FR-002**: An order that earns points MUST earn one point per whole dollar of merchandise.
- **FR-003**: An unpaid order MUST NOT earn points.
- **FR-004**: An order MUST earn points once, however often its payment is reported.

## Decisions

- Tax and shipping do not count towards the $50 (product owner): the same basket would
  otherwise earn points in one state and none in another.

## Open questions

- [NEEDS CLARIFICATION: are points taken back when an order is refunded?]
