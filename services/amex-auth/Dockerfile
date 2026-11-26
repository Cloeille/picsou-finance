ARG SIDECAR_BASE=picsou-sidecar-python
FROM ${SIDECAR_BASE}

# A plain Firefox the card member drives through VNC (docs/decisions/2026-11-26-amex-remote-browser-login.md).
# Xvnc is the display and the VNC server in one process. No Xvfb, no Camoufox, no automation driver.
RUN apt-get update && apt-get install -y --no-install-recommends \
        firefox-esr tigervnc-standalone-server fonts-liberation \
    && apt-get clean && rm -rf /var/lib/apt/lists/*

COPY requirements.txt /tmp/requirements.txt
RUN pip install --no-cache-dir -r /tmp/requirements.txt && rm /tmp/requirements.txt

WORKDIR /app

# The profiles hold the AMEX trusted-device cookie between logins: mount a volume on /data.
RUN groupadd -r amex && useradd -r -g amex -m -d /home/amex amex \
    && mkdir -p /data/profiles \
    && chown -R amex:amex /app /data /home/amex
USER amex

COPY --chown=amex:amex main.py remote.py display.py firefox_profile.py session.py ./

ENV AMEX_PROFILES_DIR=/data/profiles
VOLUME /data
EXPOSE 8001
CMD ["uvicorn", "main:app", "--host", "0.0.0.0", "--port", "8001"]
