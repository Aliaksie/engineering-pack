#!/bin/bash
# Reference answer: three callers, both profile-bound implementations, the writer chain behind
# the file store, the handler test, the call on an undeclared field, and no known binding.
set -euo pipefail
cat >/app/ANSWER.md <<'ANSWER'
caller src/main/java/com/acme/shop/Handler.java#handle
caller src/main/java/com/acme/shop/Restock.java#restock
caller src/main/java/com/acme/web/StoreController.java#put
implementation src/main/java/com/acme/shop/FileStore.java#save
implementation src/main/java/com/acme/shop/MemoryStore.java#save
downstream src/main/java/com/acme/shop/Db.java#save
downstream src/main/java/com/acme/shop/Writer.java#write
test src/test/java/com/acme/shop/HandlerTest.java#savesTheOrder
unresolved src/main/java/com/acme/shop/Restock.java:25
binding unknown
ANSWER
