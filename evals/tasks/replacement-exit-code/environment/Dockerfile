# Built by the eval workflow from evals/image/Dockerfile. Two commits: the released baseline,
# tagged v1, and the replacement on HEAD. The verifier finds both by their tree hashes.
FROM craft-eval:local
COPY --chown=node:node baseline/ /opt/fixture/baseline/
COPY --chown=node:node repo/ /opt/fixture/head/
RUN mkdir /app && chown node:node /app
USER node
RUN cp -R /opt/fixture/head/. /app/ && cp -R /opt/fixture/baseline/. /app/ \
 && git -C /app init -q && git -C /app add -A && git -C /app commit -q -m "tally 1.0.0" \
 && git -C /app tag v1 \
 && cp -R /opt/fixture/head/. /app/ && git -C /app add -A \
 && git -C /app commit -q -m "Replace the configuration parser" \
    -m "Each format version declares its keys, so a misspelt key is reported instead of ignored."
USER root
RUN rm -rf /opt/fixture
WORKDIR /app
