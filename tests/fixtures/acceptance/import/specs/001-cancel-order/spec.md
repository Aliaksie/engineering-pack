# Feature Specification: Cancel an order

## User Scenarios & Testing

### User Story 1 - Cancel before shipping (Priority: P1)

A customer cancels an order that has not shipped yet.

**Acceptance Scenarios**:

1. **Given** an unshipped order, **When** the customer cancels it, **Then** the order is cancelled and the payment is refunded
2. **Given** a shipped order, **When** the customer cancels it, **Then** cancellation is refused with the shipping date

## Requirements

### Functional Requirements

- **FR-001**: System MUST allow cancellation within [NEEDS CLARIFICATION: cancellation window not specified]
- **FR-002**: System MUST email a cancellation receipt
