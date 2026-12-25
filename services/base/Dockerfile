# Shared base for the Picsou sidecars. Three targets, each published once:
#   python   - Python runtime and the shared pins (browserless sidecars)
#   chromium - python + Playwright and its headless Chromium (browser sidecars)
#   camoufox - python + Playwright, pinned Camoufox Firefox and Xvfb
# A sidecar image adds only its user and its code on top, so Docker stores and
# pulls these layers once for every sidecar. See
# docs/decisions/2026-10-21-shared-sidecar-base-image.md.

# 3.12.16-slim-bookworm, multi-arch index (amd64 CI and arm64 local).
FROM python:3.12-slim-bookworm@sha256:935c3c5b12357a7e10caa9c1e6ca5692344d97cf229832ef584be2cec9fc03df AS python

WORKDIR /app

ENV PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1

# The backend's admin instance-status check reads this via /health to spot a
# sidecar still on a pre-base image. The chromium target overrides it.
ENV PICSOU_SIDECAR_BASE=sidecar-python

COPY requirements.txt /opt/sidecar-base/requirements.txt
RUN pip install --no-cache-dir -r /opt/sidecar-base/requirements.txt

# The shared sidecar packages: picsou_sidecar for every bank, euro_information
# for CIC and Credit Mutuel, bpce for Caisse d'Epargne and Banque Populaire. A .pth file rather than PYTHONPATH: the sidecar test
# jobs set PYTHONPATH=/app, which would hide them.
# .dockerignore excludes test helpers and local bytecode; CI mounts helpers read-only.
COPY picsou_sidecar /opt/sidecar-base/lib/picsou_sidecar
# Copy runtime modules explicitly: euro_information/testing.py contains shared
# test fixtures and must remain outside production images.
COPY euro_information/__init__.py euro_information/client.py euro_information/forms.py /opt/sidecar-base/lib/euro_information/
# Same for bpce: bpce/testing.py is the fake browser of the sidecar tests.
COPY bpce/__init__.py bpce/site.py bpce/keypad_table.py bpce/replay.py bpce/login.py bpce/shape.py \
     bpce/accounts.py bpce/accounts_parser.py bpce/per_parser.py bpce/per_client.py bpce/fetcher.py \
     /opt/sidecar-base/lib/bpce/
RUN echo /opt/sidecar-base/lib > "$(python -c 'import site; print(site.getsitepackages()[0])')/picsou-sidecar.pth" \
    && python -c "import picsou_sidecar"

# Docker starts this probe every 30 s in every sidecar, so its start-up is the whole cost. A bare
# socket under `-I -S` (no site-packages) takes a third of the CPU time of urllib.request, and a
# direct connection to the loopback never goes through HTTP_PROXY.
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD ["python", "-I", "-S", "-c", "import os, socket, sys; s = socket.create_connection(('127.0.0.1', int(os.environ.get('SIDECAR_PORT') or '8001')), timeout=3); s.sendall(b'GET /health HTTP/1.0\\r\\nHost: 127.0.0.1\\r\\n\\r\\n'); sys.exit(0 if s.makefile('rb').readline().split()[1:2] == [b'200'] else 1)"]

# Playwright's ARM64 Node downloader can crash under QEMU on a cold build.
# Run it natively. Docker's legacy builder has no automatic platform arguments,
# so local native builds fall back to Linux and the Debian package architecture.
FROM --platform=${BUILDPLATFORM:-linux} python:3.12-slim-bookworm@sha256:935c3c5b12357a7e10caa9c1e6ca5692344d97cf229832ef584be2cec9fc03df AS chromium-download

RUN apt-get update && apt-get install -y --no-install-recommends libatomic1 \
    && rm -rf /var/lib/apt/lists/*
COPY requirements-chromium.txt /opt/sidecar-base/requirements-chromium.txt
RUN pip install --no-cache-dir -r /opt/sidecar-base/requirements-chromium.txt
COPY chromium_target.py /opt/sidecar-base/
ARG TARGETARCH
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/playwright-browsers
# Only the headless shell: it is what `launch(headless=True)` starts, and every Chromium sidecar
# launches that way. The full browser would add about 440 MB on disk that nothing runs.
RUN arch="${TARGETARCH:-$(dpkg --print-architecture)}" \
    && platform="$(python /opt/sidecar-base/chromium_target.py platform "$arch")" \
    && PLAYWRIGHT_HOST_PLATFORM_OVERRIDE="$platform" playwright install chromium-headless-shell \
    && python /opt/sidecar-base/chromium_target.py verify "$arch" \
    && chmod -R a+rX "$PLAYWRIGHT_BROWSERS_PATH"

FROM python AS chromium

ENV PICSOU_SIDECAR_BASE=sidecar-chromium

# Chromium-only runtime. The official Playwright image also ships Firefox and
# WebKit, which no sidecar uses. Playwright's own `--with-deps` option would pull
# Ubuntu-only font packages that do not exist on Debian, hence the explicit list.
# openssl is the TLS fixture tool for corum-auth's navigation security test.
# libatomic1 is for the Node.js binary of the Playwright driver (1.65.1 and later).
RUN apt-get update && apt-get install -y --no-install-recommends \
        libatomic1 libnss3 libnspr4 libatk1.0-0 libatk-bridge2.0-0 libcups2 \
        libdrm2 libxkbcommon0 libxcomposite1 libxdamage1 libxfixes3 \
        libxrandr2 libgbm1 libasound2 libpango-1.0-0 libcairo2 \
        libx11-6 libx11-xcb1 libxcb1 libxext6 \
        ca-certificates fonts-liberation openssl \
    && apt-get clean && rm -rf /var/lib/apt/lists/*

# Outside /app on purpose: a sidecar that runs `chown -R <user> /app` must not
# copy Chromium into a new layer. World-readable so every sidecar user can run it.
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/playwright-browsers

COPY requirements-chromium.txt /opt/sidecar-base/requirements-chromium.txt
RUN pip install --no-cache-dir -r /opt/sidecar-base/requirements-chromium.txt
COPY --from=chromium-download /opt/playwright-browsers /opt/playwright-browsers

FROM python AS camoufox

ENV PICSOU_SIDECAR_BASE=sidecar-camoufox \
    XDG_CACHE_HOME=/opt/camoufox-cache

# Firefox runtime, including GL/Mesa for headless launches, plus a virtual display
# for headful login. Firefox needs different runtime libraries from Chromium.
RUN apt-get update && apt-get install -y --no-install-recommends \
        xvfb \
        libgtk-3-0 libdbus-glib-1-2 libx11-xcb1 libxcb-shm0 libxcomposite1 \
        libxcursor1 libxdamage1 libxi6 libxtst6 libxrandr2 libxt6 libxext6 \
        libasound2 libpangocairo-1.0-0 libpango-1.0-0 libcairo2 libgdk-pixbuf-2.0-0 \
        libnss3 libnspr4 libfontconfig1 fonts-liberation ca-certificates \
        libgl1 libegl1 libgbm1 \
    && apt-get clean && rm -rf /var/lib/apt/lists/*

COPY targets/camoufox/requirements.txt /opt/sidecar-base/requirements-camoufox.txt
RUN pip install --no-cache-dir -r /opt/sidecar-base/requirements-camoufox.txt

# Download once as root. Every sidecar user
# reads the same cache; neither /app chowns nor per-user homes duplicate Firefox.
COPY pin_camoufox.py entrypoint.sh smoke_camoufox.py /opt/sidecar-base/
RUN python /opt/sidecar-base/pin_camoufox.py \
    && chmod -R a+rX /opt/camoufox-cache \
    && mkdir -p /tmp/.X11-unix \
    && chmod 1777 /tmp/.X11-unix
