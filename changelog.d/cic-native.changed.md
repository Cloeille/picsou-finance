- **Picsou no longer ships the CIC and Crédit Mutuel container (#1330).** Remove `cic` from
  `COMPOSE_PROFILES` or the old `sidecars.cic-auth` block from your Helm values.
  `APP_NATIVE_SIDECARS=false` no longer switches these banks back to Python.
  Unset `CIC_AUTH_URL` if it points to that container.
  An explicit URL still works with a separately managed service. Admins still
  see an alert if it is unreachable. Employee savings (`cmes-auth`) is unchanged.
