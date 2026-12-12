- **Enable Banking keeps transactions in the bank's currency.** An account whose bank reports a
  currency other than EUR, such as a Polish account in PLN, stored no transactions at all: the
  importer dropped every row that was not in euros. The rows are now stored in the currency the
  bank reports, as SimpleFIN and manual rows already are, and the Budget converts them to euros
  with the current rate when it totals. A deferred-debit card's statement in that currency settles
  its own-currency debit, so the purchases and the aggregated debit do not both count.
