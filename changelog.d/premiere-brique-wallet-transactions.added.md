- **La Première Brique wallet operations (#1045).** The wallet's operations (top-ups,
  subscriptions, repayments, withdrawals) are imported as transactions on its account, never twice
  from one sync to the next. A repayment is split into the capital coming back, an internal transfer,
  and its gross interest; the CSG / CRDS and income tax La Première Brique withholds on it are lines
  of their own, as taxes. Project names and labels are shown without La Première Brique's emoji.
