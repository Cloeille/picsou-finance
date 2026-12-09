- **A movement the bank renumbers is no longer imported again (#442).** Some banks give each
  transaction a reference that is its position in the answer (La Banque Postale `2026-11-30.1`,
  Caixa Geral `9__15`), so the same movement came back under a new reference on the next sync and
  was stored twice. Such references are no longer taken as ids: the movement is recognised by its
  date, amount and description, one for one. Banks with stable references are not affected.
  Duplicates imported before stay and can be deleted by hand.
