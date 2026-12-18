- **A login CIC, Crédit Mutuel or Crédit Mutuel Épargne Salariale refuses no longer reads as a
  changed website (#1170).** When the bank showed the login form again without its usual error
  banner, or a message Picsou does not know, the connector reported "the website format
  changed", which sent reports to the wrong place. A wrong code or password is now recognised
  even outside the error banner, including Crédit Mutuel Épargne Salariale's "Votre code d'accès
  est inconnu ou votre mot de passe est faux.", and the message for it says the access may be
  locked. A notice the login page always shows no longer counts as the refusal. Any other
  refusal asks you to log in once on the bank's website to see why. The bank's message reaches
  the log, and so do the reason for any "format changed" in the desktop app and an unknown
  mobile-confirmation state; the login and password you typed, e-mail addresses and digits are
  masked.
