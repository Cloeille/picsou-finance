# Base: services/base, target `python` (Python and the shared pins, no browser): the login is
# plain JSON over HTTPS.
ARG SIDECAR_BASE=picsou-sidecar-python
FROM ${SIDECAR_BASE}

RUN groupadd -r creditagricole && useradd -r -g creditagricole creditagricole

COPY main.py bank.py accounts.py dav.py ./

RUN chown -R creditagricole:creditagricole /app
USER creditagricole
EXPOSE 8001
CMD ["uvicorn", "main:app", "--host", "0.0.0.0", "--port", "8001"]
