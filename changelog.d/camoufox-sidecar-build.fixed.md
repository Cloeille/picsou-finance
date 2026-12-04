- **Camoufox sidecar Docker builds no longer break on deleted IP-database releases.** The shared
  `sidecar-camoufox` image no longer downloads a third-party IP-location database at build time,
  and the Revolut sidecar now sets its locale (`fr-FR`) and timezone (`Europe/Paris`) explicitly
  just like American Express.
