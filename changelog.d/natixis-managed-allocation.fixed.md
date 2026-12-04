- **Natixis Interépargne: a PER managed by an insurer and held in managed allocation now syncs (#854).**
  The first sync failed with `UPSTREAM_FORMAT_CHANGED` when a plan held a "gestion pilotée"
  option: its funds are now imported as holdings. The plans are checked against the total of
  every internal account, which includes a PER an insurer manages, and a canceled demand
  without a detail no longer drops the whole operations history. Both the native Rust sidecar
  and the Python `natixis-auth` sidecar are fixed.
