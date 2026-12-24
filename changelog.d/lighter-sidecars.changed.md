- **The connectors that use Chromium are a much smaller download.** Trade Republic, Bourse Direct,
  Fortuneo, Amundi, Corum, La Banque Postale, Caisse d'Epargne and Banque Populaire share one browser
  layer, now about 200 MB smaller to download and 440 MB smaller on disk.
- **Connectors use less processor time at rest.** The health check Docker runs every 30 seconds in
  each of them costs about a third of what it did.
