ARG SIDECAR_BASE=picsou-sidecar-python
FROM ${SIDECAR_BASE}

# A plain Firefox the member drives through VNC (docs/decisions/2026-12-14-revolut-remote-browser-login.md).
# Xvnc is the display and the VNC server in one process. No Xvfb, no Camoufox, no automation driver.
# Mozilla's own Firefox release, not Debian's ESR: it is the build the live spike signed in with (Firefox 160).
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

# Root-owned and read-only for the `revoauth` user that runs Firefox: all profiles share that UID, so
# a member who reached DevTools, about:config or file:// could read another member's cookies.
# The policy closes those doors (docs/decisions/2026-12-14-revolut-remote-browser-login.md).
# The directory is made first: `COPY --chmod` would give a directory it creates the file's mode (no x bit),
# and the `revoauth` user could then not read the policy at all.
RUN install -d -m 0755 -o root -g root /etc/firefox /etc/firefox/policies
COPY --chown=root:root --chmod=0644 firefox-policies.json /etc/firefox/policies/policies.json

COPY requirements.txt /tmp/requirements.txt
RUN pip install --no-cache-dir -r /tmp/requirements.txt && rm /tmp/requirements.txt

WORKDIR /app

# The profiles hold the Revolut device cookies between logins: mount a volume on /data.
# Existing profile volumes belong to UID 999; base packages can change automatic allocation.
RUN groupadd -r revoauth && useradd -r -u 999 -g revoauth -m -d /home/revoauth revoauth \
    && mkdir -p /data/revolut-profiles \
    && chown -R revoauth:revoauth /app /data /home/revoauth
USER revoauth

COPY --chown=revoauth:revoauth main.py remote.py session.py harvest.py ./

# The base image's health check probes 8001 unless SIDECAR_PORT says otherwise.
ENV REVOLUT_PROFILES_DIR=/data/revolut-profiles \
    SIDECAR_PORT=8002
VOLUME /data
EXPOSE 8002
CMD ["uvicorn", "main:app", "--host", "0.0.0.0", "--port", "8002"]
