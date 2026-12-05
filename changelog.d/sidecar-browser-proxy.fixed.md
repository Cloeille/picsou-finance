- **Amundi and Bourse Direct behind an outbound proxy.** Their sidecars now hand `HTTPS_PROXY`
  (and `NO_PROXY`) to the browser at launch, so the API calls Playwright makes outside the page
  (Amundi positions, Bourse Direct accounts) go through the proxy like the page does instead of
  failing on DNS.
