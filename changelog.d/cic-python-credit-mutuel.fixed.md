- **Crédit Mutuel with the Python CIC connector.** On installs that run the `cic-auth` container
  (the default PostgreSQL Compose file and the Helm chart), a Crédit Mutuel login failed as
  "upstream unavailable": the container refused the bank field. It now serves both banks, like
  the in-process connector.
