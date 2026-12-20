- **The AMEX remote browser opens behind Traefik (#1400).** Traefik forwards WebSocket upgrades
  with `X-Forwarded-Proto: wss`; the app now reads it as HTTPS instead of refusing the connection
  with `403 Cross-origin request`.
