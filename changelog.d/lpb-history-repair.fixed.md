- **La Première Brique's loans history is rebuilt again after a loss LPB states later (#1442).** A point a
  sync read before LPB called a loan lost kept the lost capital and stopped every later rebuild;
  it is now rewritten lower, with a log line. A value typed by hand is never replaced.
