# The image `zap-control:local` for `api`, `gateway` and `template build`. deploy/build.sh compiles what it copies.
FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends git ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 1000 --create-home zap \
    && install -d -o zap -g zap -m 0700 /var/lib/zap-control /var/lib/zap-sessions
COPY templates/zap-editor/Dockerfile deploy/bin/zap /usr/share/zap-editor/
RUN ln -s /usr/share/zap-editor/zap /usr/local/bin/zap
COPY deploy/bin/zap-control /usr/local/bin/zap-control
USER zap
WORKDIR /var/lib/zap-control
ENTRYPOINT ["zap-control"]
