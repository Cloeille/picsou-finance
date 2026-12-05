- **A bank movement re-described between syncs is no longer imported twice (#1096).** When
  Enable Banking or SimpleFIN sends a known movement again with a shorter or longer description,
  it is matched to the stored row by its bank id, date and amount. Copies imported before this
  fix stay and can be deleted by hand.
