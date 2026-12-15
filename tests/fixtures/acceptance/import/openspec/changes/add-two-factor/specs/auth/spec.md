# Delta for auth

## ADDED Requirements

### Requirement: Two-Factor Login
The system SHALL ask for a second factor when it is enabled.

#### Scenario: One-time code required
- **WHEN** a user with two-factor enabled submits valid credentials
- **THEN** a one-time code is requested before a session is issued

## MODIFIED Requirements

### Requirement: User Login
The system SHALL issue a session on valid credentials.

#### Scenario: Valid credentials
- **WHEN** a user submits valid credentials
- **THEN** a session is issued

#### Scenario: Invalid credentials
- **WHEN** a user submits a wrong password five times
- **THEN** the account is locked for 15 minutes

## REMOVED Requirements

### Requirement: Legacy Tokens
**Reason**: Sessions replace legacy tokens.
