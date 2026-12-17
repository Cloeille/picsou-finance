- **A categorization can be undone.** The API accepts `"categoryId": null` on
  `PUT /api/transactions/{id}/category`, which puts the operation back among the ones to classify;
  the demo does the same.
