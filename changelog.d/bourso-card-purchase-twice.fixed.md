- **BoursoBank no longer counts a card purchase twice (#640).** The bank lists a purchase first
  as an authorisation, then as the posted operation under another identifier, and Picsou imported
  both. It now imports the posted operation only, so a card purchase appears once the bank has
  posted it, usually two or three days after the payment. Authorisations imported by an earlier
  version are not removed.
