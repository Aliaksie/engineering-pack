# Shipment status demo evidence

This is a fictional example handoff for change SHIP-42 at sample revision demo-r1. Its observations illustrate how to cite evidence in a demo.

| ID | Source locator | Scope | Observation and limit |
| --- | --- | --- | --- |
| DEV-1 | SHIP-42 interface review | demo-r1 | The existing shipment detail response adds an optional `deliveryStatus` field. The seeded shipment S-104 returns `delayed`. |
| QA-1 | qa-17 acceptance run | demo-r1, staging | S-104 showed **Delayed**. A shipment without the optional field showed **Status unavailable**. The run covered two staging scenarios. |
| OPS-1 | deploy-17 staging deploy record | demo-r1, staging | The staging rollout completed and the shipment endpoint passed its smoke check. Rollback rehearsal is open. DevOps owns the rehearsal. |
| ARCH-1 | SHIP-42 interface decision | demo-r1 | Reuse the shipment detail endpoint. Existing clients can ignore the optional field. QA still needs to check an older client. |

The release lead owns the rollout decision after QA records the older-client check and DevOps records the rollback rehearsal.
