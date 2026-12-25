# Base: services/base, target `python` (Python and the shared pins, no browser).
ARG SIDECAR_BASE=picsou-sidecar-python
FROM ${SIDECAR_BASE}

RUN groupadd -r example && useradd -r -g example example

COPY main.py snapshot.py manifest.json provider.json ./

USER example
EXPOSE 8001
CMD ["uvicorn", "main:app", "--host", "0.0.0.0", "--port", "8001"]
