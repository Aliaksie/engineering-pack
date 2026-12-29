//! The state a `STATE_UNAVAILABLE` failure is about, as its event's `state` attribute.

macro_rules! states {
    ($($(#[$doc:meta])* $variant:ident => $name:literal,)+) => {
        /// One kind of state Craft keeps or reads; `docs/OBSERVABILITY.md` lists the names.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum State {
            $($(#[$doc])* $variant,)+
        }

        impl State {
            pub const NAMES: &[&str] = &[$($name,)+];

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }
        }
    };
}

states! {
    /// Which task the session is bound to.
    Binding => "binding",
    /// The change record's evidence as a commit carries it.
    ChangeRecord => "change-record",
    /// The session's runs of project checks.
    Checks => "checks",
    /// Which convention proposals were made.
    Conventions => "conventions",
    /// The decisions the session holds.
    Decisions => "decisions",
    /// What the session's hooks delivered and counted.
    Delivered => "delivered",
    /// The lookup receipts of a session.
    Discovery => "discovery",
    /// Earlier sessions offered to a new one.
    Handoff => "handoff",
    /// What the session set out to do, its files and its planning evidence.
    Intent => "intent",
    /// The rules the user kept.
    KeptRules => "kept-rules",
    /// The project's value ledger.
    Ledger => "ledger",
    /// Context held for the host's next tool call.
    NextCall => "next-call",
    /// Session plans.
    Plan => "plan",
    /// The Git state of the project's repositories.
    Repository => "repository",
    /// Whether a compaction's resume was given back.
    Restore => "restore",
    /// The service setup proposal and the trackers prompts named.
    Services => "services",
    /// A bound task's record.
    Task => "task",
    /// The test runs the session saw.
    Tests => "tests",
    /// The ticket intake, its plan choice and its review offers.
    Ticket => "ticket",
    /// What the turn-end review compares.
    TurnReview => "turn-review",
    /// Task workspaces.
    Workspace => "workspace",
}
