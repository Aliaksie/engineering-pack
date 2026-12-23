//! The model-facing text `craft hook` renders, authored in `application/text/` and embedded.
//! See [`craft_engine::text`] for the template rules and identities.

use craft_engine::text::Template;

macro_rules! hook_template {
    ($name:ident, $id:literal, [$($slot:literal),*]) => {
        pub(crate) const $name: Template = Template {
            id: concat!("hook.", $id),
            slots: &[$($slot),*],
            source: include_str!(concat!("../../text/hook/", $id, ".txt")),
        };
    };
}

hook_template!(SESSION, "session", ["identity", "launcher"]);
hook_template!(LAUNCHER, "launcher", ["launcher"]);
hook_template!(HANDOFF, "handoff", ["handoff"]);
hook_template!(PLANNING, "planning", ["planning"]);
hook_template!(PLANS, "plans", ["plans"]);
hook_template!(ROUTING, "routing", ["hint"]);
hook_template!(ANSWER, "answer", ["answer"]);
hook_template!(INDEXING, "indexing", []);
hook_template!(RESUME, "resume", ["in-force", "records"]);
hook_template!(CHECKPOINT, "checkpoint", ["in-force", "checkpoint"]);
hook_template!(IN_FORCE, "in-force", []);
hook_template!(SERVICES, "services", ["services"]);
hook_template!(PRESERVE, "preserve", []);
hook_template!(UNAVAILABLE, "unavailable", ["reason"]);
hook_template!(STANDARDS, "standards", ["found"]);
hook_template!(CONVENTIONS, "conventions", ["offer"]);
hook_template!(HOOK_GAP, "hook-gap", ["notice"]);
hook_template!(ALTERED_RUNTIME, "altered-runtime", ["notice"]);
hook_template!(SERVICE_SETUP, "service-setup", ["notice"]);
hook_template!(TESTS, "tests", ["summary"]);
hook_template!(DELEGATION, "delegation", ["delegation"]);
hook_template!(STOP, "stop", ["count", "items", "lines"]);
hook_template!(TICKET, "ticket", ["reference", "read", "command", "facts"]);
hook_template!(TICKET_READ, "ticket-read", ["reference", "read"]);
hook_template!(WORK, "work", ["why", "command"]);
hook_template!(KEPT_RULES, "kept-rules", ["rules"]);
hook_template!(SCOPE_STANDARDS, "scope-standards", ["standards"]);
hook_template!(SESSION_DECISIONS, "session-decisions", ["decisions"]);
hook_template!(DECISION_CUE, "decision-cue", ["command"]);
hook_template!(PLAN_DRIFT, "plan-drift", ["task", "files"]);

/// Every model-facing template `craft` embeds, the engine's included.
pub fn templates() -> Vec<&'static Template> {
    let mut all = craft_engine::text::templates();
    all.extend([
        &SESSION,
        &LAUNCHER,
        &HANDOFF,
        &PLANNING,
        &PLANS,
        &ROUTING,
        &ANSWER,
        &INDEXING,
        &RESUME,
        &CHECKPOINT,
        &IN_FORCE,
        &SERVICES,
        &PRESERVE,
        &UNAVAILABLE,
        &STANDARDS,
        &CONVENTIONS,
        &HOOK_GAP,
        &ALTERED_RUNTIME,
        &SERVICE_SETUP,
        &TESTS,
        &DELEGATION,
        &STOP,
        &TICKET,
        &TICKET_READ,
        &WORK,
        &KEPT_RULES,
        &SCOPE_STANDARDS,
        &SESSION_DECISIONS,
        &DECISION_CUE,
        &PLAN_DRIFT,
    ]);
    all
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_template_is_well_formed_with_a_unique_id() {
        assert_eq!(
            craft_engine::text::check(&super::templates()),
            Vec::<String>::new()
        );
    }
}
