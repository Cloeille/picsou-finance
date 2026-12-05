- **A movement the bank renumbers is no longer imported again (#442).** Some banks behind
  Enable Banking give each transaction a reference that is its position in the answer (La Banque
  Postale, Caixa Geral), so the same movement came back under a new reference on the next sync and
  was stored twice. A movement whose reference is new is now recognised by its date, amount and
  description among the stored movements no reference claimed, one for one.
