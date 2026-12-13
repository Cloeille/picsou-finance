- **Recurring payment detection now works on unenriched transactions.** When a transaction has no
  stored `merchant_label` or `counterparty` (such as imported or manual rows), detection falls back
  to the normalized `description` for both grouping and labeling, so recurring charges are detected
  and merged cleanly with enriched occurrences.
