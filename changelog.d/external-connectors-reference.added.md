- **A reference external connector, to copy (#1264).** `services/example-auth` answers the whole
  contract of an external connector for a provider that does not exist, with a guide to write your
  own in Python. It is tested with every change and never published. What Picsou asks of a connector is experimental: it may change between two releases with no
  transition period, as long as its documentation says so.
