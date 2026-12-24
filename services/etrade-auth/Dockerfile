ARG SIDECAR_BASE=picsou-sidecar-python
FROM ${SIDECAR_BASE}

# A plain Firefox the stock-plan participant drives through VNC. E*TRADE refuses the login of
# a browser with remote debugging attached (docs/decisions/2026-12-24-etrade-stock-plan-sidecar.md).
# No automation driver, no password storage, no automatic relogin.
# The signing key is checked against Mozilla's published fingerprint before use.
ARG MOZILLA_KEY_FINGERPRINT=35BAA0B33E9EB396F59CA838C0BA5CE6DC6315A3
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates wget gnupg \
    && install -d -m 0755 /etc/apt/keyrings \
    && wget -qO /etc/apt/keyrings/packages.mozilla.org.asc https://packages.mozilla.org/apt/repo-signing-key.gpg \
    && gpg --show-keys --with-colons /etc/apt/keyrings/packages.mozilla.org.asc \
        | grep -q "^fpr:::::::::${MOZILLA_KEY_FINGERPRINT}:" \
    && echo "deb [signed-by=/etc/apt/keyrings/packages.mozilla.org.asc] https://packages.mozilla.org/apt mozilla main" \
        > /etc/apt/sources.list.d/mozilla.list \
    && printf 'Package: *\nPin: origin packages.mozilla.org\nPin-Priority: 1000\n' > /etc/apt/preferences.d/mozilla \
    && apt-get update && apt-get install -y --no-install-recommends \
        firefox tigervnc-standalone-server matchbox-window-manager fonts-dejavu fonts-liberation \
    && apt-get purge -y gnupg wget && apt-get autoremove -y \
    && apt-get clean && rm -rf /var/lib/apt/lists/*

# Root-owned and read-only for the `etrade` user that runs Firefox: all profiles share that UID,
# so a member who reached DevTools, about:config or file:// could read another member's session.
RUN install -d -m 0755 -o root -g root /etc/firefox /etc/firefox/policies
COPY --chown=root:root --chmod=0644 firefox-policies.json /etc/firefox/policies/policies.json

COPY requirements.txt /tmp/requirements.txt
RUN pip install --no-cache-dir -r /tmp/requirements.txt && rm /tmp/requirements.txt

WORKDIR /app

RUN groupadd -r etrade && useradd -r -g etrade -m -d /home/etrade etrade \
    && mkdir -p /data/profiles \
    && chown -R etrade:etrade /app /data /home/etrade
USER etrade

COPY --chown=etrade:etrade main.py remote.py session.py ./

ENV ETRADE_PROFILES_DIR=/data/profiles
VOLUME /data
EXPOSE 8001
CMD ["uvicorn", "main:app", "--host", "0.0.0.0", "--port", "8001"]
