# The sandbox of a hosted session: Git and a static `zap` with the web client in it. Built by
# `zap-control template build <this directory>`, with `zap` beside this file (deploy/Dockerfile puts it there).
#
# No start command: the editor starts after the clone, with a token that must not be in the snapshot.
FROM debian:stable-slim
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates
COPY zap /usr/local/bin/zap
RUN chmod 0755 /usr/local/bin/zap && zap --version
USER user
WORKDIR /home/user
