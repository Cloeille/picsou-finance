- **An instance can declare connectors that live outside Picsou (#1264).** `APP_EXTERNAL_CONNECTORS`
  names each one with its URL, a key of its own goes with it, and an administrator reads what each
  says of itself and what is wrong with it. What Picsou asks of a connector is experimental: it may change between two releases with no
  transition period, as long as its documentation says so. The name a script gives its
  pushes is refused when it holds a character that is not seen.
