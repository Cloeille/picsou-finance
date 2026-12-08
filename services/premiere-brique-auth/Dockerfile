# Base: services/base, target `camoufox`. LPB's sign-in form carries a reCAPTCHA v3
# token that headless Chromium does not get past: the session runs in a real, headful
# Firefox under the shared Xvfb entrypoint.
ARG SIDECAR_BASE=picsou-sidecar-camoufox
FROM ${SIDECAR_BASE}

WORKDIR /app

RUN groupadd -r brique && useradd -r -g brique -m -d /home/brique brique \
    && chown -R brique:brique /app
USER brique

COPY --chown=brique:brique main.py export_parser.py xlsx.py ./

ENV SIDECAR_PORT=8001 \
    XVFB_DISPLAY=:98 \
    XVFB_SCREEN=1366x768x24
EXPOSE 8001
CMD ["sh", "/opt/sidecar-base/entrypoint.sh"]
