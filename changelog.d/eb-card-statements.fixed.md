- **Deferred-debit cards an Enable Banking bank publishes statement by statement: one account per
  card (refs #668).** Some banks (observed: La Banque Postale) publish each monthly statement of a
  deferred-debit card as a separate card resource, so every statement became an account whose
  amount kept counting as a debt after the current account had paid it, and new accounts appeared
  each month. The statements of a card are now one card account: it owes only what is still to be
  debited, shows the last statement and its debit date, takes the card's name, and the monthly
  debit on the current account is tagged as an internal transfer so the purchases are not counted
  twice in the budget. Accounts created for earlier statements are merged into it.
