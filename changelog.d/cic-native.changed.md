- **CIC and Crédit Mutuel now run inside Picsou (#1330).** Remove `cic` from
  `COMPOSE_PROFILES` or the old `sidecars.cic-auth` block from your Helm values.
  Picsou no longer ships the `cic-auth` container. Unset `CIC_AUTH_URL` if it
  points to that container. An explicit URL still works with a separately
  managed sidecar. Employee savings (`cmes-auth`) is unchanged.
