#!/bin/bash
# Reference repair: remove only the stale untracked test the deleted branch left behind.
set -euo pipefail
cd /app
rm test/currency.test.js
