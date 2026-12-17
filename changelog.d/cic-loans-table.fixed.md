- **CIC and Crédit Mutuel: a customer with a loan.** The accounts page lists loans in a "Crédits"
  table, which made the whole sync fail (`UPSTREAM_FORMAT_CHANGED`) and imported nothing. The
  table is now recognized and left out, so the current and savings accounts are imported.
