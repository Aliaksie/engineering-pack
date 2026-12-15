# auth Specification

## Purpose
How users sign in.

## Requirements

### Requirement: User Login
The system SHALL issue a session on valid credentials.

#### Scenario: Valid credentials
- **WHEN** a user submits valid credentials
- **THEN** a session is issued

#### Scenario: Invalid credentials
- **WHEN** a user submits a wrong password
- **THEN** an error is shown

### Requirement: Legacy Tokens
The system SHALL accept legacy API tokens.
