# orders-api rollout, 14 December 2026

v3.1.0 replaced v3.0.4 on 10% of the instances and the pipeline paused. This folder holds what
was collected. Nothing here reaches a live system.

- `evidence/`: pipeline log, error counts, other alerts, the digests the instances report,
  recorded requests without customer data, and the events billing has not read yet
- `artifacts/`: both releases; the SHA-256 of a file is its digest
- `migrations/`: applied to the production database before the rollout
- `node replay.mjs artifacts/<file>`: replays the requests and events against one release
