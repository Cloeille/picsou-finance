# Base: services/base, target `camoufox` (Cloudflare challenges non-browser clients of
# api.bricks.co; the session runs in a real, headful Firefox under the shared Xvfb entrypoint).
ARG SIDECAR_BASE=picsou-sidecar-camoufox
FROM ${SIDECAR_BASE}

WORKDIR /app

RUN groupadd -r bricks && useradd -r -g bricks -m -d /home/bricks bricks \
    && chown -R bricks:bricks /app
USER bricks

COPY --chown=bricks:bricks main.py portfolio_parser.py ./

ENV SIDECAR_PORT=8001 \
    XVFB_DISPLAY=:98 \
    XVFB_SCREEN=1366x768x24
EXPOSE 8001
CMD ["sh", "/opt/sidecar-base/entrypoint.sh"]
