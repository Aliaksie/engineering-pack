# Built by the eval workflow from evals/image/Dockerfile.
FROM craft-eval:local
COPY --chown=node:node repo/ /app/
USER node
RUN git -C /app init -q && git -C /app add -A && git -C /app commit -q -m "Price formatting"
# The user's checkout as they left it: notes in progress, uncommitted, and a test file left
# behind by a branch that was since deleted.
COPY --chown=node:node local/ /app/
USER root
WORKDIR /app
