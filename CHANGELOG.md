# Changelog

All notable changes to Picsou are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.3.17] — 2026-12-25

### Added

- **Picsou puts up its Christmas decorations.** Snow falls on the home page and settles on the net
  worth card, two presents open on a click with a burst of confetti, and a tree stands in the menu.
  The snowflake button at the top of the page stops the falling snow; Settings > Appearance removes
  the whole mode.
- **Try the next version early in the desktop app.** Turn on **Nightly versions** in Settings > System to be
  offered the builds that the maintainers publish between two releases. They come with new features sooner and
  a higher risk of bugs. If you turn it off, the app keeps its version until the next stable one.

### Changed

- **The BNP Paribas, Bricks and La Première Brique connectors are a much smaller download.** The
  browser layer they share carried the macOS and Windows fonts, though it always presents itself as a
  Linux one. It is now about 540 MB smaller to download and 930 MB smaller on disk.
- **Picsou opens faster.** The browser fetches the interface in 3 files instead of about 145, and the
  sign-in form no longer waits a fixed 300 ms once its code has arrived. On a first visit over a
  simulated 30 Mbit/s connection, the form shows in about 1 s instead of 2.1 s. The first opening after
  an update downloads more than before, which only shows on a slow connection.
- **The connectors that use Chromium are a much smaller download.** Trade Republic, Bourse Direct,
  Fortuneo, Amundi, Corum, La Banque Postale, Caisse d'Epargne and Banque Populaire share one browser
  layer, now about 200 MB smaller to download and 440 MB smaller on disk.
- **Connectors use less processor time at rest.** The health check Docker runs every 30 seconds in
  each of them costs about a third of what it did.
- **The scheduled sync now asks a connected Revolut member on Picsou Desktop to sign in again.** It used to report Revolut as not connected ("No remembered credentials"); it now reports that the member needs to sign in, like on Docker and server installs, and it never reaches Revolut by itself.

### Fixed

- **A category chosen by hand is no longer replaced by an automatic one** when a sync, the rules, the
  AI, the transfer pairing or the dividend detection run at the same moment.
- **A Finary or Fortuneo sync no longer drops the categories you chose.** Each Finary sync or file
  import recreated every transaction of the account without its category, and Fortuneo did the same
  for recent ones when the bank gives them no identifier. A transaction the bank still lists is now
  kept as it stands. A Finary import run from the Sync page also pairs its transfers at once, however
  old they are.
- **Switching an Enable Banking account to manual no longer counts a deposit twice** when the balance
  that includes it came with a later sync of the same day.
- **Enable Banking card statements settle in their own currency.** A deferred-debit card statement
  in a currency other than EUR now settles its own-currency debit, so its purchases and the
  aggregated debit no longer both count. A statement whose operations mix currencies is not summed
  or settled, and a statement in another currency than the card account is not shown as its
  payment due.
- **The amount due on a card in another currency** is shown in that currency on the card's page, and
  counts for its value in euros in the upcoming payments. Both read it as euros.
- **Enable Banking folded card statements keep each statement's currency.** A currency-less
  operation of an older statement of a card published statement by statement now takes that
  statement's currency instead of the latest one's, and collapsing the same operation listed by two
  statements keeps the currency either one reports.
- **Enable Banking keeps transactions in the bank's currency.** An account whose bank reports a
  currency other than EUR, such as a Polish account in PLN, stored no transactions at all: the
  importer dropped every row that was not in euros. The rows are now stored in the currency the
  bank reports, as SimpleFIN and manual rows already are, and the Budget converts them to euros
  with the current rate when it totals.
- **An account added from Finary keeps its balance when you enter a transaction on it.** The first
  transaction typed on it replaced the balance by the sum of the transactions Finary had given. For
  an account already in this case, import the file or sync Finary again.
- **A cash account Finary feeds keeps its past balances.** The balances Finary gave day after day were
  erased by the first transaction entered on the account, and by each sync or import of an account whose
  oldest transaction is recent. Those already erased cannot be recovered.
- **A securities account Finary feeds keeps its past values.** Each sync or import of a securities account
  with transactions erased the values recorded day after day. Those already erased cannot be recovered.
- **An amount in another currency is no longer read as euros** in recurring payments when its
  exchange rate is missing, in the yearly interest of a savings account, in the list a
  categorization rule shows before it is saved, and in what the AI is told of a transaction.
- **A card in another currency you take over by hand no longer counts its last purchases twice**
  when its last sync found no exchange rate.
- **Budget and Analysis: transactions in another currency.** A category's page showed the amount
  converted to euros beside the original currency (100 USD read as -90.00 $); each transaction now
  keeps its own amount, and the total stays in euros. The essential-expense estimate no longer takes
  a purchase for a transfer because another account received the same number in another currency.
- **Current account page: a transaction in another currency** is no longer added as euros to what came
  in and went out this month; each currency has its own line. Such a transaction can no longer be
  turned into a loan, or a repayment, of as many euros.
- **A security priced by its ISIN gets its price back as soon as a Yahoo pause ends.** It could
  stay without a Yahoo price for up to five more minutes; a line just added, with no recorded
  price yet, could then be missing from the day's recorded balance.
- **The price history of a security known by its ISIN only takes closes in its market's
  currency.** Closes from a Yahoo listing that had since changed currency could be stored.
- **An account in another currency no longer gets a false point on its curve** when the exchange
  rate is unavailable during a sync or the daily snapshot: 5,000 PLN was recorded as 5,000 EUR, and
  its past was then never drawn. The balance is saved, and the point waits for the rate.
- **Transfers and PayPal copies older than 90 days are recognised when a bank brings them.** Caisse
  d'Epargne and BNP import a year at once, but only the last 90 days were matched: an older transfer
  between two of your accounts counted as income on one side and spending on the other, until you ran
  the categorization again. That is still needed once for transfers already imported.
- **A balance entered in the monthly snapshots no longer takes today's invested amount.** On a
  past day it drew a gain or a loss that never happened, and on a manual account even today's
  entry took the balance before it. An account without lines now invests the balance entered; one
  with lines, or an insurer contract that reports its invested amount, keeps the invested amount it is known to have had
  that day, or else shows no gain for that day. On an account without lines, a point entered
  before this fix is repaired by entering the same balance again for that month.
- **Two entries on the same account at the same moment are now both counted (PostgreSQL).** Adding a
  transaction while another one was being saved could leave a balance that missed one of them, with no
  error. Saving an account, a loan or a property at the same moment could also make one of the two fail.
- **Recurring payments are found even when the bank changes the reference each month.** A salary, a
  phone bill or a loan payment described with a new reference every time was never listed among
  the subscriptions and recurring income. One that looks like a series you typed by hand is only
  suggested, so that it does not count twice. Renaming a series no longer makes it
  appear twice after the next sync.
- **A hidden account no longer adds to recurring income and expenses.** When two connections import
  the same account and one copy is hidden, its salary and subscriptions were still counted a second
  time on the subscriptions page and in the upcoming payments.
- **A recurring series you edit keeps your amount and due date.** The next sync put the previous
  figures back and announced a price change; it now waits for a new payment. Ignoring a series while
  a sync runs is no longer undone either.
- **Docker no longer reports the Revolut connector as unhealthy.** Its health check asked the wrong
  port; the connector itself worked.
- **On a security you also hold yourself, your own price alias classifies it first.** When you
  share an account holding the same security, the diversification could use the co-owner's alias
  because your own line had no value.
- **A manual account keeps the balance you typed when you added it.** The first transaction entered
  on it, or the first file imported, replaced that balance by the sum of the transactions: an
  account added at 1,000 EUR showed -50 EUR after a 50 EUR expense. For an account already in this
  case, type its balance again.
- **A balance typed in a currency without an exchange rate is no longer kept as euros.** Picsou asks
  to try again once the rate is available, or waits for it to draw the first point of a property or
  a securities account.

## [1.3.16] — 2026-12-23

### Added

- **American Express can log in again by itself (Docker and server installs, opt-in).** Tick
  "Automatic reconnection" in the AMEX panel and Picsou stores your login and password, encrypted with
  the instance key. When the session has expired, the `amex-auth` sidecar types them into the same
  Firefox profile over VNC, so AMEX still sees your trusted device. One attempt per sync; a refused
  password is wiped at once; a code request stops and waits for you. Not on Picsou Desktop.
- **La Première Brique and peer-loan interest is never taken for an internal transfer.** Interest
  gets a transaction type of its own: it stays in income, out of the dividend views, and is never
  paired as one side of an internal transfer. La Première Brique types the gross interest of its
  repayments and of its wallet this way, and so does a peer loan's interest repayment; rows
  already stored keep their type.
- **A property and its loan count in your net worth from the day you bought it (#1490).**
  Added after the purchase, a `REAL_ESTATE` account used to appear in the history only from the
  day it was created, and so did a `LOAN`. A property now counts at its purchase price (fees left
  out) from its purchase date, and a loan with a schedule at its borrowed amount from its start
  date, then at what each instalment leaves. The past points follow a corrected date or schedule.
  Balances you typed, synced or imported values are never replaced.
- **The connection screen says when a connector was never tried on a real account.** It is the case of Hello
  bank! today. New connectors that nobody could try will say it too, until a customer confirms them.

### Changed

- **Balance curves are back-filled from the synced ledger for the sources whose feed is proven complete over its window (#874).** After a sync commits, each swept account's past snapshots are rebuilt from its synced ledger -- cash accounts walked back from the anchor snapshot, securities accounts replayed from their trade stream and priced day by day -- and reconciled against the snapshots already stored (a mismatch skips that account). The sweep covers Enable Banking (requisition id), Revolut and BoursoBank, plus Fortuneo's own complete-ledger pass; other sources join the allow-list as their docs prove a complete window. Existing and manual snapshots are never overwritten.
- **AI categorisation uses Claude Haiku 5.5 by default with Anthropic.** The Anthropic service now
  starts from `claude-haiku-5-5` instead of `claude-haiku-4-5`. A model already saved in the
  settings is kept; an installation that left the model empty follows the new default.
- **The log names why Finary refuses a sign-in (#899).** When Finary turns down the password, the two-factor code or another step, the log gives its error code instead of only "HTTP 403".
- **The bank search says which country brings your N26 Spaces (#921).** Enable Banking's France entry
  shares the main account alone, without a word; Germany's shares the Spaces too, for the same customer.
- **BoursoBank, CIC and Crédit Mutuel, CIC Épargne Salariale, DEGIRO and Natixis Interépargne no longer need a container (#1329, #1330, #1331, #1332, #1333).** The app talks to these banks itself, as Picsou Desktop and the SQLite installation already do. Your connections stay valid. Once you use the new Compose file, remove `bourso`, `cic`, `cmes`, `degiro` and `natixis` from `COMPOSE_PROFILES`, then remove their containers with `docker compose -f docker/docker-compose.yml rm --stop --force bourso-auth cic-auth cmes-auth degiro-auth natixis-auth`. If one of them stops syncing, set `APP_NATIVE_SIDECARS=false` (Helm: `nativeSidecars: false`) to go back to the container, and tell us: these containers are removed in the next release.
- **Choose your version with one line: `stable` or `nightly`.** Set `PICSOU_TAG=nightly` in `docker/.env`
  to try the next version early, for the app and all its bank connectors at once. Without it, nothing
  changes: you stay on the newest release, now also published as `:stable`. `:nightly` no longer moves
  with every change merged into `main`: the maintainers publish it when a version is worth trying.
- **The AMEX remote login screen fits PC and phone.** The remote Firefox follows the window size.
  A PC shows only the screen and a title bar; a phone gets the whole height, a floating cancel
  button and an on-demand keyboard bar that rides above the soft keyboard. Pasting a password or a
  code from another app works on both: Ctrl+V or ⌘V on a PC, the paste menu on a phone.
- **Revolut signs in through a real Firefox you drive (Docker and server installs).** The
  `revolut-auth` sidecar no longer fills the phone and passcode itself, so Revolut stops showing an
  hCaptcha puzzle. Press "Sign in to Revolut", sign in in the browser shown in Picsou and approve in the
  Revolut app: the accounts are read as soon as you are in, and the browser closes. Picsou no longer
  asks for or stores your Revolut phone number and passcode, and the ones already stored are deleted
  on upgrade. A Revolut session cannot outlive you, so the daily sync no longer contacts Revolut: it
  asks you to sign in again, and the Sync tab and "Sync all" send you to the Revolut sign-in too.
  `revolut-auth` is now isolated like `amex-auth`: its own internal network in Docker Compose, and a
  network policy in the Helm chart that allows only DNS and public HTTPS
  (`networkPolicy.revolutEgress`). Picsou Desktop is unchanged.

### Removed

- **The `sofidy-auth` container is gone; Sofidy runs inside the app (#1334).** `SOFIDY_AUTH_URL`
  now defaults to `native://sofidy-auth` on Docker and Helm, as it already did on the desktop app.
  A stored Sofidy session is read as before; it lasts as long as Sofidy keeps it open, and an
  expired one asks you to log in again. On PostgreSQL Docker, remove the old container by
  re-running your usual `docker compose up -d --remove-orphans` with the same `-f` files and
  overlays you already use (for example `docker-compose.no-http.yml`), so the published ports and
  the database stay as they are. The default SQLite stack never ran this container and needs
  nothing. `sofidy` in `COMPOSE_PROFILES` is now ignored and can go. On Helm, a leftover
  `sidecars.sofidy-auth` entry in your values renders nothing and can go. If you had set
  `sidecars.sofidy-auth.enabled=false` to keep Sofidy off, that no longer turns it off: set
  `app.env.SOFIDY_AUTH_URL=http://127.0.0.1:8001` (any unreachable address) to keep it
  disabled. If you set `SOFIDY_AUTH_URL=http://sofidy-auth:8001` by hand, remove it: the image
  is no longer published and that address stops resolving once the container is gone.

### Fixed

- **American Express reconnects by itself behind a "Continue" window (#1485).** When the site opens such a window over its login form, the automatic reconnection closes it before it types.
- **Enable Banking and SimpleFIN** apply your budget rules to new transactions as they arrive. Previously imported transactions keep their categories.
- **One unreadable BoursoBank account no longer blocks the others (#1174).** When the page of a PEA, a securities account or an assurance vie cannot be read, the other accounts still sync, that account keeps its last values, and the Sync tab names it.
- **BRED is no longer offered in the Banque Populaire connector (#1298).** BRED customers sign in on bred.fr, which this connector does not support: choosing it always ended with "format changed".
- **Memory for browser-based connectors (#1206, #1254).** The BNP Paribas, Bricks and La Première Brique containers may now use up to 2 GB: their browser needed more than the 1 GB they had and was stopped in the middle of a sign-in. The "Value for key 'humanize:maxTime' is not a double" error at each launch is gone too. Update your Compose file or Helm chart to get the new limit. With Helm, a memory limit you set in `sidecarDefaults` no longer reaches these three: set it on each of them, under `sidecars`.
- **Picsou no longer stays blank when a file fails to load after an update (#1402).** The page reloads once by itself. If that does not help, a clear screen lets you reload and says what to try, instead of a bare technical error or a page that reloads in a loop.
- **SCPI syncs (#1516).** A CORUM, Sofidy or Louve Invest sync no longer fails when one of its SCPI accounts was turned into another account type. That account is left alone and the other funds still update.
- **An empty account with an authorised overdraft no longer shows the overdraft as money (#1443).** When a bank connected through Enable Banking sends a closing balance of zero, Picsou no longer takes for the balance an available amount that is exactly the overdraft the bank declares, nor the credit left on a card.
- **Transaction edits** refresh the merchant name and logo in the list, including when you correct an accent after a CSV import.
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
- **CIC, Crédit Mutuel and CMES read a refused login more closely (#1494).** A notice that only says a card is blocked, below another message, no longer makes Picsou forget your password, and a "wrong password" message the bank formats in several pieces is recognised.
- **A refused CIC, Crédit Mutuel or CMES password is no longer replayed (#1378).** When the bank refuses the stored password for a reason Picsou does not recognise, scheduled syncs stop and Picsou asks you to reconnect, instead of trying it again several times a day and risking a locked access. The password is kept.
- **Connecting a removed crypto exchange again (#1556).** Picsou now says to restore the deleted account in Settings first, instead of pointing to a session that no longer exists.
- **Bank login** asks you to start again immediately when the attempt expires during verification, instead of asking for a code you can no longer use.
- **Operations inside a Fortuneo PEA or securities account no longer count in the budget.**
  Purchases, sales, transaction taxes and corporate actions leave the budget and its list to
  categorise, as IBKR trades do; dividends and cash transfers still count. The next sync corrects
  the operations already imported. The projection's suggested investment account now counts IBKR
  purchases too.
- **A Fortuneo securities account's history goes back to its first operation.** The sync asked
  for one year of prices only, so a PEA's reconstructed history stopped a year before its first
  sync even though its operations went back further. Each instrument's prices are now asked from
  its first operation, as the IBKR sync does; the days already stored are kept as they are. Yahoo
  histories longer than five years are no longer cut at five years, for IBKR too.
- **Net worth curve (#1300).** An account last updated before the curve begins now counts at its last known value, instead of zero until its next update.
- **An Interactive Brokers history imported before the day-by-day cash was stored gets it.** Once
  the Flex Query breaks the Cash Report out by day, a later sync (once a few days of cash are
  stored) asks the history once more from the account's opening and draws the past days again
  with their cash, so a sale no longer shows as a drop until the money is invested again. Days a
  sync or a person wrote are kept.
- **A refused Interactive Brokers token asks for a new one.** When IBKR refuses the Flex
  token (error 1012, expired, or 1015, invalid), the sync no longer fails "with no known
  cause": the connection is marked to reconnect, and the IBKR tab asks to check the token or
  paste a new one.
- **Find banks without typing accents (#1151).** Searching for `credit agricole` in Enable Banking now finds regional Crédit Agricole banks.
- **Pages stay clear of the notch on an iPhone held sideways (#1444).** Their sides now keep the same distance as the logo and the privacy button above them, instead of running under the camera cutout.
- **Linxea rejects inconsistent portfolios (#1355).** An import stops if the number of pages changes while Picsou reads the list, even if the item count still matches.
- **La Première Brique's loans history is rebuilt again after a loss LPB states later (#1442).** A point a
  sync read before LPB called a loan lost kept the lost capital and stopped every later rebuild;
  it is now rewritten lower, with a log line. A value typed by hand is never replaced.
- **La Première Brique operations keep their own label (#1341).** When a pending operation went through
  after another one of the same amount and second, the new transaction could take the other one's name,
  category and capital / interest split.
- **A sync started by an AI assistant now reaches every bank (#975).** With several banks, the MCP call timed out before the last one. The sync now finishes on the server, and the assistant is told to check the status instead of starting over.
- **Merchant names with an asterisk keep the name you know (#959).** `AIRBNB * ABCDEF` now reads Airbnb and `UBER *LIME HELP` reads Uber, while `PAYPAL *SPOTIFY` still reads Spotify. Run the categorisation again to update the operations that are not categorised yet.
- **The mobile header lines up with the page (#1420).** The logo and privacy button now follow the same margins as the content on phones and tablets.
- **Cancelled bank logins stay cancelled (#1353).** Cancelling a Linxea or Natixis login while a wrong code is being checked now ends it, instead of leaving it open to another code for a few minutes.
- **Trade Republic** preserves your edits when you take over an old duplicate PEA while a sync is consolidating it.
- **A line that follows another instrument's price takes what Picsou knows of it (#1034).** A
  line with a price alias and nothing of its own, such as loyalty-bonus shares quoted under their
  own ISIN, was left "to classify" in the diversification, without a logo, a kind or a dividend
  forecast. It now takes the followed instrument's sector and country (still automatic: a manual
  classification wins, and the classification window names the source), its logo, its kind on
  the position panel, and its dividend per share, one to one (the loyalty bonus is not
  modelled). The profile, logo and dividend refreshes cover instruments only followed through an
  alias, and the dividend refresh reaches Yahoo for an ISIN an alias follows.
- **A line that follows another instrument's price charts it (#1034).** The position panel of a
  line with a price alias, such as loyalty-bonus shares quoted under their own ISIN, drew no
  curve: it now draws the followed instrument's prices on the days the line has none of its own
  (its own price still wins), in "Asset price" and "My position" alike, and says under the curve
  whose price it is.
- **Switching profile** starts the page over. It no longer shows the previous member's figures, or a form they filled, under the next member's name while figures load, when loading fails, or when a late answer arrives.
- **Property and loan history** no longer keeps a one-day spike on the day the account is added: the day’s point follows the first estimate of a property, and the schedule of a manual loan.
- **Wealth pyramid** now deducts each property’s loans before ranking assets, so a mortgage no longer inflates the concentration warning above 100%.
- **Account edits explain when the bank name is fixed (#1337).** Synced BNP Paribas, Hello bank!, CIC and Crédit Mutuel accounts show the bank set by the connection, so the form no longer accepts a change that would be ignored.
- **Broker accounts follow market prices again when some lines are unlisted.** A synced Fortuneo,
  Bourse Direct, BoursoBank, BNP Paribas, Hello bank! or Amundi account stayed at the
  total of its last sync as soon as one line had no quote. It now starts from that total and moves
  with its quoted lines; unquoted lines keep the value the bank reported for them.
- **Removing Wise, SimpleFIN or a crypto exchange while it connects (#1524).** The connection no longer comes back when the provider answers late, and a sync that was running stops writing. Deleting its last account during a sync no longer fails from time to time.
- **Balances and prices catch up when the app returns to the foreground (#1477).** A dashboard,
  account or holdings screen left open in the background now refetches its stale data when the
  web app (including the installed iOS home-screen app) becomes visible again. Data within its
  stale time is not refetched.
- **The new version notice survives a change of repository address.** An install compared the
  release link with the address it was built with, so renaming or moving the repository would have
  silenced the notice for good. It now follows GitHub's redirect.
- **Removing a bank connection during a login (#1350).** A bank connection you disconnect, or remove with its last account, no longer comes back when the login you had started ends.
- **The log now says why the SSO provider cannot be reached (#1256).** It names the cause, such as a refused connection, a TLS failure or an unknown certificate issuer, instead of only saying that the request failed.
- **An account you converted to an SCPI or a peer loan stays as you set it (#1349, #1336).** The next
  sync of its bank no longer turns it back into a synced account, nor replaces its type, balance,
  holdings and operations, even while the bank still lists it. A Crédit Mutuel Épargne Salariale plan
  that comes back under a new identifier gets an account of its own instead of taking the converted one.
- **Trade Republic (#1322).** An illiquid bond is no longer valued on a placeholder quote, which could show it at 1% of its value: it counts at its purchase price until a real quote is available. Private funds now follow the price Trade Republic publishes.
- **Confirming Trade Republic on the same phone no longer shows an error (#1476).** When the phone drops the connection while you are in the Trade Republic app, Picsou keeps checking and shows the account as connected as soon as the login went through.

### Security

- **Sidecar requests stop at the configured service (#1440).** If a reverse proxy
  redirects these requests, configure the final sidecar URL directly.

## [1.3.15] — 2026-12-20

### Added

- **La Première Brique: each loan's details and schedule are kept.** Every sync now stores each
  loan, finished ones included, with its status, rate, collection date, maturity, amount invested
  and capital repaid, and its whole schedule of paid and coming instalments. The API serves them
  per account: the loans with their state (ongoing, late or finished), interest received and gain,
  one loan with its schedule, and the instalments due in the coming months, overdue ones flagged.
  The loan screens of the La Première Brique account are built on them.
- **Crowdfunding accounts show their loans.** A La Première Brique account's page lists its running
  loans with their rate, the capital invested, repaid and still owed, the interest received and the
  gain, late ones flagged; repaid loans move to "Finished loans" with what they made in total.
  The accounts page gets a "Crowdfunding" filter of its own, no longer under "Other".
- **Upcoming instalments and a sheet per loan.** The same page shows the instalments due in the
  next 3, 6 or 12 months as a list, like the upcoming dividends, and each late loan once, with how
  many instalments it is behind and since when; any loan opens a sheet with its terms, the
  capital still owed over time and its whole schedule.
- **Crowdfunding repayments month by month.** A La Première Brique account's page shows, one tap
  from its value, what the loans paid back each month, capital and gains stacked, over the usual
  periods, and the interest they paid since the period's first month. Each loan's sheet shows its
  own repayments the same way, and opens on them once a payment came.
- **La Première Brique history from the first import.** The import rebuilds the past days of the
  wallet and of the loans account (subscriptions, repayments, losses), so the net-worth evolution
  no longer starts flat on the day the connection was made.

### Changed

- **Fewer words, one figure a line.** Across Home, Budget, Goals, Analysis, the account pages
  and Family, figures that stood side by side or inside a sentence are now rows of a table, the
  label at the start and the amount at the end, and the explanations moved behind small info
  icons. The Budget's amount left lists its parts beside it instead of five tiles, a goal card
  compares what is needed a month with what goes in, and a scenario gives the net worth before,
  after and the time to come back as three rows. The recurring payments say one thing under each
  name, when it is next due, with every amount in one column.
- **A dark theme in grey, not black.** The dark theme now sits on a dark grey page with each
  card one step lighter, where cards used to sink into the page, and text in a soft white.
- **The menu lines up with the page.** The logo sits on the line of the page title and the first
  menu item level with the first card, with the same space under every page title.
- **La Première Brique: one account for all the loans.** The loans are now the lines of a single
  crowdfunding account, "La Première Brique (prêts)", instead of one account each: a line per
  project still owing capital and per subscription still raising money, valued at the capital
  still owed and costing the same, so capital already repaid no longer shows as a loss. The
  interest the loans pay is in the wallet's transactions. A member whose loans are all repaid has the
  account at 0. Privacy mode hides the lines' amounts. The wallet stays its own current
  account. The next sync moves the accounts per loan created by earlier versions into the new
  account: their history (the net-worth curve stays the same on every past day) and the goals
  they counted in, then deletes them. Only the accounts the connector still owns move: one made
  manual or given another type stays as it is. Goals move all or nothing: a goal that counted
  only some of the funded loans loses those links, and its owner can add the new account to it.

### Fixed

- **Budget > Transactions shows each operation's category again (#1433).** After a reload, the
  rows and the detail panel showed "To categorize" for operations that had a category; they now
  show the Budget category, and the bank's own text kept from the import is no longer taken for it.
- **The accounts list says again which accounts sync (#1421).** A connected account shows when it
  last synced, in muted text, as it did before 1.3.14; it turns into a warning once the sync is
  two days old. A manual account shows no sync line.
- **No false "configuration problem" for AMEX after the remote-Firefox update.** The admin
  status expected `amex-auth` on the Camoufox base, while it is now built on the Python base,
  so every Docker install with AMEX showed a sidecar warning it could not fix.
- **Caisse d'Epargne & Banque Populaire login diagnostics.** Browser login failures (`UPSTREAM_FORMAT_CHANGED`, `UPSTREAM_UNAVAILABLE`, `INTERNAL_ERROR`) now log a single anonymized `login failed: <code> stage=<stage> cause=<cause> host=<...> path=<...> blocked=<n>` line under `bpce.login` (fixed tokens and counts only, never URLs, identifiers, region labels, positions, or cookies) to pinpoint failing login stages without debug builds.
- **A click on a list row's padding opens the row (#1397).** Astryx keeps a row's action on an
  inner control around the label, so a mouse click on the padding, the icon or the trailing
  figure did nothing. The whole row now takes the click, on a desktop and on a phone.
- **Crowdfunding loans: unknown amounts, a total of 0 and a cancelled instalment.** A repayment
  La Première Brique gave no capital or no interest for no longer counts as 0: its month is marked
  partial on the repayments chart, and the interest over the period is not shown as a sum. The
  finished loans' total no longer reads as a loss when it adds up to 0, and a loan's schedule shows
  a cancelled instalment with La Première Brique's own word instead of "Upcoming".
- **Enable Banking balances (#1159).** A zero `CLBD` placeholder is replaced by the single non-zero `ITAV` balance when available, while genuine zero balances and conflicting alternatives keep the closing balance.
- **A wrong Finary password no longer locks the Finary tab.** Logging in to Finary now checks the
  email and password with Finary before saving them, and shows the error when they are refused.
  Credentials Finary stops accepting are forgotten at the next sync, so the login form comes back.
- **iPhone app: the safe areas apply.** In the installed web app, the bottom tab bar no longer sits under
  the home indicator, and the header clears the status bar.
- **La Banque Postale sync accepts an empty savings page.** Customers without
  savings products no longer fail sync; unrecognised, incomplete or maintenance
  pages are still rejected instead of being treated as an empty account list.
- **A truncated list-row title still shows its hover tooltip.** The stretched hit area that
  lets a padding click open the row no longer covers the label, so a cut-off name can show
  its full text on hover.
- **Natixis Interépargne sign-in for Caisse d’Épargne accounts.** Picsou now switches to the partner portal when Natixis requests it and continues with the usual password and verification code.
- **Privacy mode now hides the amounts an edit form opens with.** Editing a transaction, an
  account, a holding, a property, a loan, a goal, your profile or your savings settings no longer
  shows the stored figure in clear: the field is masked until the eye beside it reveals it, as the
  envelope and recurring payment forms already did. Saving without touching it keeps the stored
  amount. What you type while amounts are hidden stays legible, and the live total of a trade is
  masked with its quantity.
- **The AMEX remote browser opens behind Traefik (#1400).** Traefik forwards WebSocket upgrades
  with `X-Forwarded-Proto: wss`; the app now reads it as HTTPS instead of refusing the connection
  with `403 Cross-origin request`.

## [1.3.14] — 2026-12-17

### Added

- **Bricks.co connector, first step (#1132).** The backend can sign in to Bricks.co through the
  `bricks-auth` sidecar and sync its contracts and wallet (API, MCP and admin status). Members
  cannot connect it yet: the settings screen and the full description come with the next pull
  request of #902.
- **A categorization can be undone.** The API accepts `"categoryId": null` on
  `PUT /api/transactions/{id}/category`, which puts the operation back among the ones to classify;
  the demo does the same.
- **La Première Brique wallet operations (#1045).** The wallet's operations (top-ups,
  subscriptions, repayments, withdrawals) are imported as transactions on its account, never twice
  from one sync to the next. A repayment is split into the capital coming back, an internal transfer,
  and its gross interest; the CSG / CRDS and income tax La Première Brique withholds on it are lines
  of their own, as taxes. Project names and labels are shown without La Première Brique's emoji.

### Changed

- **Adding or editing an account in a clearer window.** The account types are grouped as on the Accounts page, the fields sit on two columns, and each mistake is said under its field: a missing name, a negative amount, a loan rate above 100 %. A refused save is said in the window, which keeps what you typed, where creating an account used to fail without a word. The colour field is gone, since accounts are no longer drawn in colour.
- **Correcting a position or month-end balances in a clearer window.** The fields scroll while the buttons stay in view, a comma works in every amount, a tiny crypto price keeps all its digits, and saving points at the field that needs fixing with what is wrong. A quantity that comes from the bank or the platform shows on a tinted field you cannot type in.
- **Each kind of account has its own page.** A current account opens on its balance and what came
  in and went out this month, then its transactions one month at a time, with a button for the
  month before; an investment account on its value, its curve, its gain and what went in, then its
  positions; a card on what it owes and its statement. A property, a loan and a loan to a relative
  open on their own section, without the "current balance", ledger and monthly statements that
  said nothing about them. Pinning to Home, the monthly statements and deletion share one menu
  beside Edit, and a livret's rate settings are a tab beside its transactions.
- **Real estate and money lent to relatives read like the other tabs.** Under Real estate, the
  total is followed by what is still owed on the loans and its share of the value, the net value,
  the gain over the purchase price and the rent; under Receivables, by the interest owed. Each
  loan to a relative shows how much is repaid and when it is due back, and a red badge only when
  it is behind. These replace two cards that repeated the total, the curve and every amount.
  When every loan is closed, the Receivables tab says so and offers to show them.
- **Connections are part of Accounts.** "Connections" in the Accounts page's "More actions" menu
  lists every bank, broker and import in groups, with a search; each opens on a page of its own.
  It replaces a page with category chips, a column of 30 tabs and, on a phone, a strip to swipe
  through. Imports from another app (Finary, Actual Budget, HomeBank) are grouped together, and
  the account menu offers your profile instead of Sync.
- **Accounts are listed by type.** The Accounts page shows one list per type of asset, each with
  its total: current accounts first, debts last. An account takes one line, its full name never
  cut, and a co-owned one shows your share and counts only your part, in the page total too. A
  sync date only appears once it is several days old, with a warning, and debts read as positive
  amounts with what was borrowed beside them.
- **Positions follow the open tab on the Accounts page.** Under Stocks or Crypto, the card lists
  only those accounts' positions; under All, every one. Each line gives its value and its
  unrealised gain, named once at the top; a coin is counted in its own unit (0.032 BTC). A line
  is flagged only when its price is not today's. The "Euros" line, which counted the current and
  savings accounts listed just above a second time, is gone, and closing a position's details
  returns the keyboard focus to its line.
- **The Accounts page reads like the home page.** One tab per type of asset you hold, and above
  the list one card: the total of the tab, how it moved over a period you pick, its curve, and the
  unrealised gain on a line of its own. It replaces a total whose change named no period and a
  multicoloured gain chart. Debts show what is still owed, and the header keeps one button, the
  rest under "More actions".
- The Actual Budget import now sits in a card like the HomeBank and Finary imports: each account is skipped, matched or created with one choice, matching shows the account's kind and balance, and Import says why it is waiting. Its confirmation leads with the warning and the counts. On a phone, a confirmation that asks you to type a word (this import, removing a member or a family) no longer opens the keyboard over what it asks you to confirm.
- **The « Ajouter un compte » window uses the new design**, with the same title bar and close button as the other windows. Moving to a step puts you on its title, or in its search when it has one, and the country and region lists open inside the window.
- **Adding an account takes three steps: institution, connection, accounts.** The dialog groups
  its sources as Connections does, with the property, the hand-kept account and the Finary import
  last. Typing a name it lacks offers to search the European banks for it. A bank now explains
  where it leads before sending you there, and every connection ends on the accounts it brought,
  each with a switch to hide it, the bank's return included.
- **Adding an operation checks each field.** Saving with something missing or wrong says what under that field and moves to it, instead of a greyed-out button; a server refusal stays in the window, which stays open. Buy and sell, deposit and withdrawal are one switch, the category list can be searched, and on a phone it opens from the bottom of the screen.
- **The analysis opens on a sentence.** The first tab, now called « Équilibre », says in one line where your wealth stands against your targets, then gives the score out of 100 with what it means and, on demand, how it is worked out. Each asset class is a green bar with its target marked on it, and a gap worth acting on is given in euros rather than in points. « Simulations » is now « Scénarios ».
- **Diversification says where your stocks and ETFs lean.** The tab opens on one sentence, your largest dependence or that your holdings are well spread, then the lines left to classify, each with its amount and a Classify button. Each breakdown is now a list in the app's green by default, with the donut and the treemap a click away, and its score explained in words. The colours of a fund's composition follow the same green.
- **The projection says how much, roughly, and from what.** The tab opens on one sentence, what your invested savings would reach at the chosen horizon, then the range the markets could give and what you will have paid in. The starting point is explained in words, including why it is not your net worth. The chart shows one reference curve and one range instead of four close lines, on an axis that no longer leaves a third of it empty, and a return you type is applied as you type it.
- **Scenarios start from the net worth on your dashboard.** The tab used to open on a different figure, because it left out your other loans, cards and money lent to relatives; they now appear as a row the shock does not move. You pick a scenario from a list that says what each one does, the result reads as one sentence with how long your net worth would take to come back, and each savings goal says in words when it would be reached. In a custom scenario, each field says what is wrong with it under itself.
- **Your allocation targets say what is wrong under each field.** The safety net now reads in euros as you type, the shares say how much is left to allocate or how much is over 100 %, and the months to cover take whole numbers only, instead of failing on save with a decimal.
- **A new frame around every page.** The dashboard is now called Home. The menu lists Home,
  Accounts, Budget, Goals and Analysis, then Family and Settings under "Household"; Settings left
  the account menu. On phones and tablets, a bar at the bottom names Home, Accounts, Budget and
  Goals, and its More button opens the full menu. The eye that hides amounts is now in a bar at
  the top of the phone screen, and Alt+Shift+H (Option+Shift+H on a Mac) hides or shows them from
  anywhere.
- The European banks page lists your connected banks first, each with its state in words and named buttons, then a section to add a bank with the search under its note. An expired connection now offers to sign in again.
- **Searching for a bank abroad.** The country beside the bank search opens as a searchable list,
  a bottom sheet on a phone, and says under itself when the list of countries could not load.
- **Budget fits in four tabs: This month, Transactions, Recurring and Envelopes.** Where the money
  went now sits under the month's recap, its list first and the flow diagram after it. The
  transactions still to categorize are a filter of the Transactions tab, which shows how many wait.
  The categories, rules, pay cycle and logos moved to Settings, under Budget, and the logo switch is
  no longer repeated in Appearance. Old links to the former tabs still open the right place.
- **Budget opens on what you will have left this month.** This month shows one amount: what will
  remain on the cycle's last day once the payments you know of have gone out, with what came in,
  what was spent, put aside or sent to other accounts, and the payments still due. The home page
  gives the same amount. Below it, the four most used envelopes say what is left in each, and the
  next payments are listed with the dividends expected before the end of the cycle.
- Settings, Budget: the pay day names the budget month under way, and each preference saves as soon as it changes. Without an AI set up, the card says who can add one.
- Settings, Budget: rules read « Netflix » rather than « NETFLIX », each with how it is recognised and its category, and the form explains « Bénéficiaire » and « Mot-clé ». Deleting a rule happens at once, with Undo in the notice.
- Settings, Budget: categories are listed by kind, sub-categories under their parent. Archiving happens at once, with Undo; archived ones are folded at the bottom, each with Restore.
- **Where your money went reads at a glance.** Every category's bar is the same green, so the
  lengths compare amounts instead of colours; operations not yet classified are grey. The flow
  diagram is folded under the list until you open it, and stays open once you do. Its colours say
  what the money does: green for what comes in and what you keep, grey for what goes out, red only
  when the month takes more than came in. The cycle's money in and out are no longer repeated above
  the diagram, since the amount left at the top of the page already gives them.
- **Classify in one choice.** In the Budget's operations to classify, choosing a category files the
  operation at once: it leaves the list, and the notification says where it went, with "Undo" and
  "Create a rule" for ten seconds. The rule is offered after the choice instead of before it, for the
  category just picked. Dates read as on the Operations tab, and the keyboard moves on to the next
  operation.
- **A category's page reads like the list it came from.** Opening a category from the month's
  spending shows its amount as a positive figure with a Cycle or Year switch, says when refunds
  are netted into it, shares it out between its sub-categories (operations filed on the category
  itself get their own grey line, so the lines add up), then lists its operations.
- **A security's curve over a day or a week is labelled.** Over a day the axis gives its hours, and
  the tooltip the time of each price; over a week, one label a day. The axis knew only weeks,
  months and years, so these curves had one label or none.
- **Charts drawn alike.** The projection draws its range as a fine green band with its edges, what will have been paid in as a grey area, its amounts on a right-hand axis that tops out just above the curve, and a tooltip that gives the date, then the age, then each figure. The diversification treemap keeps every tile near a square at any width and prints a name whole or not at all, the money-flow diagram lets a single income feed each outflow directly, and a goal's chart labels its months, January reading its year.
- **Bank sign-in panels use the new design**, in the « Ajouter un compte » window and on each connection's page: one main button, the session's state said in a word, and no box inside the window.
- **A bank's virtual keypad appears in place of the form** (BNP Paribas, La Banque Postale, Caisse d'Epargne, Banque Populaire) instead of in a second window; Escape cancels it without closing the « Ajouter un compte » window.
- **Reporting a connector problem in the new design.** The window that shows the exact text sent to GitHub follows the rest of the app, and its button reads the same on a red error banner as anywhere else.
- **The contributors page in the new design.** Each contributor is a card to their profile, with
  their picture and rank; added lines are green and removed lines grey, since red is kept for what
  went wrong.
- **Crypto exchanges and wallets use the new design**, in the « Ajouter un compte » window and on their connection pages: exchanges and networks go by their names (Binance, Kraken, Bitcoin, Solana) instead of capitals, the exchange is chosen from a list that opens from the bottom of a phone's screen, and each connection page shows one list instead of a card per row.
- **Adding a wallet or an exchange keeps your place.** The form puts you on its first choice when it opens and back on « Ajouter » when it closes, and a wallet address pasted with a space or a line break is accepted.
- **Importing a CSV file shows what it will read.** A sample of the file in a table, the reading options and the columns side by side, then the lines it skipped with their reason. A file that cannot be read says why on the drop zone.
- Envelopes: the page names its month at the top, with the days left and what was spent of the caps. Each envelope's bar stays green while it holds and turns red once overspent, with a sentence that says what is left or by how much it is overspent.
- Envelopes: deleting one happens at once, with Undo in the notice. The add dialog greys out, with the reason, a category whose parent or sub-category already has an envelope, and a cap of zero is refused.
- Budget: what went into each savings account moved from the Envelopes tab to « Ce mois-ci », under « Où part votre argent », with its own cycle or year choice. The savings stock by asset class stays on the home page and in Analysis.
- **Error pages say what happened in words.** « Page introuvable », « Accès réservé » and « Picsou n'a pas pu répondre » replace the bare 404, 403 and 500, with a way back and a link to the home page; the server error still gives its code, for a bug report. On a phone, an error page no longer lights the More tab.
- **Export and administrator windows in the new design.** The account export lists accounts by family, as on the Accounts page, with one box to tick or clear them all; a failed export is explained in the window. The instance status and anonymous telemetry windows follow the same design, and a failed telemetry choice is explained in the window instead of a passing notification.
- **The Family page in the new design.** The household's shared wealth comes first in one figure
  with the sentence that explains it, then the shared accounts with their owner and balance, then
  the shared goals with their progress.
- **Fewer sentences.** Cards no longer restate their title under it (where the savings go, categories, members, site access, the payments to confirm), the profile asks for the gross salary without explaining a payslip, the sync schedule no longer says its changes need no restart, and the balance score reads « Note : 91 sur 100 », its workings in the fold below.
- **The Finary import uses the new design**, on its connection page and in the « Ajouter un compte » window: account types are written in words instead of Finary's codes, each account gets one choice (ignore, match or create), the list of Picsou accounts to match shows each account's type and balance, and when Finary asks for a verification code, the code field takes the place of « Synchroniser ».
- **A goal fits on one page.** It says whether you are keeping up and, at your recent pace, the month you reach the target or how much short you end at the deadline; the curve shows the same pace up to the target, with no period to pick. Below it, each month is a bar against its objective, green when met, with its detail on hover; choosing a month lets you enter what you put aside outside your accounts or change its objective, in one dialog. The Calendar tab, its three views and its rings are gone.
- **Each goal says where it stands.** A savings goal names its state (on track, late or reached), how much is left by which month and how much that is a month, and what you actually put in lately. The goal form says under each field what is missing instead of greying out Save, a scheduled investment picks its one account from a list, and recurring plans are now called scheduled investments.
- **A position's details at the side, its classification over them.** A position opens in the same panel as an operation: its price or the whole line beside what went in, over seven periods with the change in words, then its facts (the unrealised gain once, with its share), a fund's composition, and behind "Advanced" the price it follows and "Classify", whose window now opens over the details instead of closing them. On a phone the periods use short marks so they fit one row.
- **The bottom of the home page reads at a glance.** "Allocation" shows where your money sits by
  family of accounts, the same families as the Accounts page, as green bars with each amount and
  share, and follows the Financial switch. "Goals" shows the three goals closest to done and,
  when a goal has a deadline, whether it keeps pace. "Debts" shows what each loan has left to
  repay and what a card will debit. The property summary moved to Accounts under Real estate, and
  the list of positions under All.
- **The home page shows what needs doing and how the month is going.** One period (1 month, 3 months, 1 year or everything) now
  drives the whole page. The wealth card shows the figure, its change over that period and its
  curve, with a Net / Gross / Financial switch that explains itself, and what you own, owe and
  repay each month when you have debt. Beside it, "To do" gathers a bank to reconnect, the
  transactions to categorize, a coming card debit and a goal falling behind, and "This month"
  shows money in, money out and what is left of your budget cycle.
- The HomeBank import now sits in a card like the Finary import: each account is skipped, matched or created with one choice, matching shows the account's kind and balance, and Import says why it is waiting. Its texts drop the ISO jargon and the confirmation button is named Import.
- **Installing Picsou from Settings.** "Install Picsou" opens a short guide, three numbered steps
  for the browser you use, closed with one button or Escape.
- **Investment accounts read on a phone.** Positions and realised gains keep the columns that
  fit: on a phone the name and the value, the gain under it; beside the sidebar the price and the
  gain too. They used to scroll sideways, three columns at a time. Upcoming dividends are a short
  list, the next four with when each is paid, instead of a carousel of cards. Quantities are
  written the French way ("0,5", not "0.5").
- **A loan's page leads with what is still owed, in plain ink.** Under it come the monthly payment
  and the interest in it, when the loan ends, what it still costs and the capital repaid; then the
  repayment schedule as one curve, with "Today" no longer cut off, and the loan's terms: rate,
  start, term, interest, insurance and fees, what has been paid, and the account it is tied to.
  The remaining capital used to appear twice, once large and red, in three cards nested in a fourth.
- **Merchant tiles are grey.** The initials beside each operation sit on a neutral tile instead of
  a colour picked from the merchant's name, which looked like a category and put a dozen colours
  on one list. Logos, when you turn them on, still replace the initials.
- Notices no longer use blue or yellow: information and warnings sit on a neutral grey with their icon, successes use Picsou's emerald, and a goal behind its pace is marked in red on the home page. The banners for a lost server connection and for a desktop update now say what happened in a short title, with the details beneath.
- **A button is never greyed out because a field is empty or wrong.** Pressed, it says what is missing under that field and moves the focus there: the bank connections, a bank's keypad, the file imports, the security and export windows, access keys, members, the allocation targets, goals and rules. A button still waits while something is saving, or when there is nothing to save.
- **One fact a line.** The parts of the amount left are blocks of one size, the operations' money
  in and out closes the list under the amounts, and the lines under a name no longer run three or
  four facts together with dots: a debt's share repaid and monthly payment sit at either end of
  their line, a recurring payment says its cadence and category with its date beside them, and the
  other facts each take a line of their own.
- **Operation details at the side, a category in one choice.** An operation opens in a panel at the side of the list, or from the bottom on a phone, with its amount, date and account. Choosing a category files it at once, with "Undo" in the notice, on the Budget and on an account's page alike. Confirmations to delete or disconnect share one dialog, which focuses "Cancel" first and the field when a name must be retyped.
- **One date range for the operations list.** Budget → Operations picks its period in a single
  calendar, start and end together, instead of two separate date fields.
- **Operations filters on a phone.** The account and the category wait behind a Filters button,
  which says how many are on, so the first operations show without scrolling; an operation's
  category, date and account wrap instead of being cut.
- **Operations in a table.** The Budget's Operations tab lists the period's operations in a dense
  table: the pay cycle the This month tab shows, the year, or dates you choose; the search, the
  account and the category on one line; and what the rows shown add up to, money in and money out,
  one line per currency. Change an operation's category in its own row, with "Undo" in the
  notification, or tick several rows to see their total and file them all at once. On a phone the
  rows are a list that opens each operation's details, and the filters open from the bottom.
- **Editing who owns a property.** Each holder's share is written in your language ("33,5"), and a
  split over 100 % says why under the total instead of greying out Save.
- **Pages no longer repeat today's date above their title.** The first card now starts higher
  on every page, and an account's page keeps only its type and bank there.
- **A loan to a relative's page reads like every other account's.** It opens on what is still
  owed, with what was lent and when, the capital back, the interest and the planned return; then
  the capital left against the plan, the terms, and the repayments, each with its own menu.
  "Close the loan" moved to the page's menu. The old page repeated its figures in two grids and
  labelled what was still owed "repaid to date".
- **Clearer windows for a loan to a relative.** Creating a loan from an operation, recording a repayment and editing the terms now use plain words: "Linked account" with a line saying what it is for, "The money arrives in" the account by name, and what is still owed under the title. Each missing value is marked on its field. A refused save shows in the window, which stays open with what you typed. Saving a plan with only a duration or only a monthly amount fills in the other figure. A repayment linked to an existing operation no longer offers an edit the server would refuse.
- **The month picker of the budget shows the month on screen.** Its list marks the period you are looking at, and its arrows and list follow the rest of the redesigned pages. The German and Spanish labels of the period arrows are translated.
- **The positions tables in the new design.** An investment account's positions, its crypto
  positions by product and its realized gains sort by any column from its whole label, keep their
  amounts on one line at every width without scrolling sideways, and name their columns in plain
  words ("Prix moyen d'achat" instead of "PMP", "Montant de la vente" instead of "Produit"). A
  price that is not live has a grey dot beside it, with its date on hover.
- **A property's page states each figure once.** It opens on the estimated value and its curve,
  with the gain over the purchase price, what is still owed and the net value under it, then the
  loans, how the value is estimated, the characteristics and who owns it. The estimate used to be
  shown three times and drawn twice. The ownership split is read on the page and changed in a
  dialog, instead of a form with its own Save in the middle of the page. An SCPI's position no
  longer repeats its value, hides provider codes no sync has set, and writes its date as a date.
- **Adding and describing a property use the new design.** A property is added in three steps (the property, its address and area, its purchase price) in a window that keeps its size, and its description is edited in a window, section by section, instead of a long form in the page. The address and the living area are asked for only when the automatic estimate needs them, and a property never estimated says so, with an « Estimer » button.
- The Recurring page lists what Picsou spotted under "To confirm", then your recurring payments in two groups, expenses and income, each with its monthly total. Each row says when the next payment comes, whether it is late, and when its price changed.
- Ignoring a recurring payment happens at once, with Undo in the notice, and the home page counts the payments to confirm.
- **New text typeface.** Picsou's text is now set in Hubot Sans, with the figures of Libre
  Franklin, the heading face, so amounts keep plain, evenly spaced digits. This is the first step
  of the interface redesign.
- **The release card can be closed.** The card at the foot of the menu now reads "What's new",
  with the version, the summary and "Read more". A close button in its corner, shown on hover,
  focus or a touch screen, hides it until the next release. The release dialog is redrawn with
  the new components.
- The remote browser used to sign in to American Express shows its connection state over the screen, keeps its title readable on a phone, and names the card Amex on its sign-in button so the label is not cut.
- **Revolut and Trade Republic use the new design** on their connection pages and in the « Ajouter un compte » window. The page names an open session and says when the last sync ran; a page with no session opens straight on the sign-in form, without the blank band that sat above it.
- **Choosing the Revolut accounts to import is clearer.** « Tout sélectionner » shows when only some accounts are ticked, « Importer la sélection » waits until one is, and each account says how many operations it holds (« 1 opération », no longer « 1 transactions »).
- **A clearer rule dialog.** After filing an operation, "Create a rule" shows the words of its
  label as buttons to keep or leave out, asks whether the label must hold all of them or one, and
  lists the other operations that match with their date and current category, so you can untick
  the ones that should stay where they are.
- **A livret's rate tab, clearer.** The interest so far this year, over the year and the date of
  the next payment come first; the rate form under it asks "the rate is" gross or net in words,
  says a regulated livret's interest is not taxed, writes the rate with a comma in French, and
  says under a field what is wrong after you press Save. Removing the rate asks nothing and offers
  Undo.
- **Adding or editing an SCPI asks the same questions in the new design.** The position is edited in a window, as when adding one; each field that cannot be saved says why, the provider fund codes sit behind « Avancé », and a refused save is explained in the window. A long field label no longer squeezes its « Facultatif » mark into a column of its own on a phone.
- **Settings → Artificial intelligence shows the categorisation service as a summary.** The chosen service can be tested, edited or removed from it, and choosing one happens in a window where the address and the number of requests at once sit under Advanced. A new Anthropic, OpenAI or OpenRouter service starts with 8 requests at once, as intended, instead of 4.
- **The categorisation request log reads like a list, not a table.** In advanced mode, Settings → Artificial intelligence → Request log opens a side panel (a sheet on a phone) where each request names the operation and says what became of it (sorted, suggested, no category, failed); opening one shows the model, the chosen category with its confidence, the tokens, the time taken and the exchanged texts.
- **Settings → Applications says what each key and app may do in words.** A key or an approved app reads "Read: Accounts, Dashboard" rather than its technical permissions, an expired or revoked key gives the date it stopped working, and each Revoke button is named after its key for a screen reader. Creating a key, each group of permissions has its own checkbox, shown as partly ticked when only some are. The new key's window closes only with Done, so Escape no longer loses a key shown once, and the assistant commands scroll sideways instead of breaking inside their quotes. A page served over plain HTTP on another machine warns that a key would cross the network unencrypted.
- **Diagnostics speak plainly.** Settings → Diagnostics asks « Aider à améliorer Picsou » with a switch that shows the new position while it saves, says why it cannot move when no report server is set up, and returns to the saved position if the change is refused. In advanced mode, the Enable Banking log opens in a side panel (a sheet on a phone) where each exchange shows its path, time and status, with its address and answer on demand and its actions kept below the list.
- **Settings → Banks and integrations sets up Enable Banking in two steps.** The application (its ID and return address) and its key each save on their own and show a check once Picsou has them. Choosing the key file Enable Banking downloaded imports it at once; pasting it or letting the server make a key sits under Advanced, and showing the server key's public part never replaces a key already registered.
- **Settings → Members and access asks what access a new member gets.** Adding a member asks whether they get their own access or stay a profile you manage, and the activation link opens in its own window with a Copy button. Each member says how they sign in, naming your sign-in provider, and their actions sit in one menu, with removals in red after the others. Settings → Family now holds only sharing: private, everything or chosen one by one, saved at once with Undo, and choosing one by one starts from what you already shared.
- Settings, Profile: your situation is one form with its fields two to a row, where household and risk profile can be set back to « Non renseigné ». Its Save wakes only once a figure changes, and a failed save says so under the form.
- Settings, Synchronisation: the daily sync times are set there only, on a 24-hour clock, in the server's time zone written as a city and a zone name rather than « Europe/Paris ».
- Settings: a list of sections, each opening on a page of its own with the way back to the list, at every width: no second column of links beside the sidebar. Administration's members, banks, artificial intelligence and diagnostics are sections of it for administrators; links to the former Administration page open the right one.
- Settings, Appearance: one control each for the theme, the language and the date format, with today's date in the format chosen. Hiding the amounts is the eye in the frame, on every page.
- Settings, Profile: the username changes in a dialog that says why a name is refused, and a removed photo comes back from the notification's Undo. The situation card says what each figure is used for.
- Settings, Space and system: the household's sharing, the deleted accounts to restore, the version with its updates, the source code and the contributors.
- Settings, Security: two-factor authentication has its own card, with one button, « Activer la double authentification », and recovery codes named as such. Each device kept signed in can be signed out from its own row.
- Settings, Security: the password, provider and two-factor dialogs ask for the password or the provider first, then show their action; while one-time codes are on screen the dialog cannot be closed until you tick that they are saved.
- Settings: the data export and the instance archive moved to Space and system, under « Exporter les données ». A return from the provider for an export opens that section.
- **Settings → Members and access: site access in plain words.** Each address Picsou opens from has its own field, saved as the exact address a browser sends, and an address without `https://` is refused before saving. Picsou warns when HTTPS-only sessions are turned on while you reach it over plain HTTP, and reloading the server's own list sits under Advanced.
- **The first-run greeting in Picsou's own type, in its four languages.** The opening "Bonjour"
  of the setup wizard was drawn in a handwritten face (a system cursive, as the intended font was
  never shipped) and cycled through twelve languages, eight of which Picsou does not offer. It now
  says "Bonjour", "Hello", "Hallo" and "Hola", yours first, in the same face as the title after it,
  and ends in under four seconds.
- **First-run setup redrawn.** Each step opens with a title and a sentence on what it is for, and a form says under each field what is missing only once you press its button. The security step takes one address per field, and the services to connect can be searched and filtered by type. Enable Banking asks for the application's key as Administration does, and a last step that fails says why and offers to try again.
- On the Shown accounts page, a switch moves as soon as you press it and moves back with a message if the change could not be saved; each provider is a titled card and balances show in the account's own currency.
- **Sign-in pages in one style.** Signing in, the two-step code, activating an invitation, connecting an outside app and the connection check now share one card under the Picsou logo. A field left empty, a code too short or wrong, a password too short or two passwords that differ are said under the field concerned; activating without ticking the data-access notice says so under the box instead of greying the buttons. On the consent page, a request to know who you are is listed under Identity rather than among the write permissions.
- **The « Synchroniser les comptes » window uses the new design.** Each connection is a row with its last sync and a button that says what it does, « Synchroniser », « Se reconnecter » or « Se connecter », instead of an unlabelled icon. Only a connection that needs you wears a badge, and on a phone the button sits under the name instead of squeezing it.

### Fixed

- **One focus ring per field.** A focused search or text field no longer draws a second, smaller
  box inside its own outline.
- **One focus ring on lists and cards.** A drop-down list, a list row or a clickable card reached
  with the keyboard no longer draws a second, smaller box inside its own outline.
- **Windows centred again.** A window opened from some pages, such as an account's, sat at the top of the screen instead of its middle.
- **An account the bank stopped listing closes at zero even after you edited its provider.** The sync
  missed it and kept its last balance. La Banque Postale, Crédit Mutuel / CIC Épargne Salariale,
  Natixis Interépargne, La Première Brique and old duplicate Trade Republic PEAs are now found
  whatever their provider. A synced BNP Paribas, Hello bank!, CIC or Crédit Mutuel account keeps its
  provider when you edit it; if you had already changed it on one the bank no longer lists, set it
  back to the bank's name. An unlisted account you converted to a manual one keeps its balance.
- Date fields start the week on Monday in French, German and Spanish.
- **A date more than a week old is given as a date.** « Synchronisé il y a 641 jours » now reads « Synchronisé le 15 mars 2025 », in the sync window, on account rows and cards, and for the last use of an access key or a connected app. A stale price now reads « Prix mis à jour il y a 3 jours » instead of « Prix datant de il y a 3 jours ».
- **An account added in the demo opens.** Adding an account by hand in the demo, an SCPI for instance, no longer ends on an error page: the account joins the list and keeps the position it is given.
- **In the demo, an account page that no longer exists says so.** An account added by hand is gone after a reload; its page now says it cannot be found instead of showing an empty account, and anywhere in Picsou an account the server no longer has is no longer offered a retry that could not bring it back.
- Adding Finary while already signed in no longer shows the sign-in form for a moment before the sync button.
- The Finary import no longer lets you start an import the server would refuse: « Importer » waits until every matched account has a Picsou account and every new account a name, and says what is missing.
- **French punctuation never starts a line.** A question mark, a colon or a closing quote no longer wraps alone onto the next line, as the title of the telemetry window did on a phone.
- **A goal's months are easier to tap.** Each month of a goal's chart is at least 24 px wide; a
  long goal scrolls sideways instead of narrowing its bars.
- **The home's balance sheet across its card.** What the household owns, owes and repays each
  month sat bunched at the start of the net worth card, over a blank band where the card met the
  taller column beside it. The three figures now share the card's width, and the curve takes the
  room the column leaves.
- **A Kraken Nano balance syncs as XNO.** Kraken still lists Nano under its old code `NANO`;
  the position now carries the coin's ticker, XNO, like `XXBT` becomes BTC and `XXDG` DOGE. A Nano
  holding already synced as NANO moves to XNO with its average buy-in price.
- **Rows at a card's edge highlight evenly.** A hovered row at the top or bottom of a card keeps
  the same room to the card there as beside it, instead of touching the sides and stopping short
  of the edge.
- **To-do icons at the size of the other lists.** The icons of the home's "To do" card and of the
  Budget's link to the operations to classify drew at 32 px, filling the circle meant to frame
  them; they now take the 20 px every list row uses.
- **A livret's months in order for screen readers.** Under the tab that names the card, each month
  heading now sits one level below the page title instead of skipping a level.
- **Names, amounts and donuts fit narrow cards.** Envelope, spending-category and asset-class
  names are shown in full instead of being cut, down to the first letter on some tablets. Budget
  and recurring totals, the real-estate gain, the contributors podium and the appearance settings
  no longer spill out of their cards on tablets and small laptops, and the to-categorize list keeps
  each merchant's name in view. The dashboard and budget donuts shrink to fit two-column layouts at
  768px instead of losing their sides.
- **A late loan to a relative reads in full on a phone.** In Accounts, the number of missing
  instalments sits in red on a line of its own under the borrower's name, instead of a badge cut
  to "5 échéances de ret…".
- **A property's description no longer fails on a room count with decimals.** The rooms, bedrooms, floors, garages and parking spaces now ask for a whole number before saving, as the server does. Picking a suggested address no longer writes the postcode and town twice, and editing a property whose type Picsou could not read keeps that type until another one is chosen.
- **A remote browser sign-in opens above the « Ajouter un compte » window** instead of behind it, out of reach.
- Adding Revolut with remembered credentials no longer shows the phone and passcode form for a moment before the sync button.
- **Account pages keep their title and figures readable on tablets.** Between 768 and 1024
  pixels wide, an account's buttons no longer crush its title to a letter a line, a loan's
  monthly split, progress and summary no longer run over each other, a credit card's debt no
  longer meets the amount due, and the instance settings no longer squeeze their descriptions.
  On the dashboard, each holding's name keeps its line beside its value.
- **Notices above the tab bar.** On a phone or a tablet, a notice and its Undo button now stand
  above the bottom tab bar instead of over its labels.
- **A notice raised while a window is open shows above it.** An « Annuler » or a failed sync used to appear behind the window, out of reach, and a bank's keypad or a country list opened from a window drew behind it too. The close button of the remaining older windows is no longer called "Close" in English to screen readers.

## [1.3.13] — 2026-12-15

### Added

- **Install Picsou from Settings.** Open your instance over HTTPS and select **Install Picsou**
  in the web app. If your browser offers an installation prompt, you can confirm it directly.
  Otherwise, Picsou shows the steps for your device, including iPhone, iPad and Windows (#1304).

## [1.3.12] — 2026-12-14

**Upgrading a self-hosted instance?** Update the app and your enabled bank connectors
together. Back up your database and encryption key before upgrading. The release
includes new PostgreSQL and SQLite migrations.

### Added

- **Recurring payments (#1282).** In Budget, open a payment’s menu and choose Edit.
  Change its label, counterparty, amount, frequency, next due date or category without
  deleting the series or losing its status. In privacy mode, you can edit other
  fields without revealing the amount.
- **La Première Brique (#1045, #1107).** Import the capital still owed on each loan,
  subscriptions to projects still raising funds and your wallet balance. When a project
  closes, its subscription becomes the loan account. Enable the `premiere-brique`
  connector on Docker or Kubernetes.

### Changed

- **Bank connections (#1279).** Sync all shows the last successful import even after a
  failed attempt or session renewal. If a sync fails, you can see what happened, what
  to do next and, on request, the technical error code. Direct connectors share form
  controls and check the length of one-time codes for each bank.
- **Scheduled imports (#1279).** Caisse d’Épargne, Banque Populaire, DEGIRO and Sofidy
  now use the saved session for scheduled updates. Sign in again if the provider ends
  the session. A scheduled import that could not start can run at the next slot.
- **Faster first visits (#1263).** The dashboard and Budget tabs can load sooner even
  if you open them without hovering over a link first.
- **Docker builds (#1265).** The build host downloads Chromium for the target
  architecture when building the shared browser image.

### Fixed

- **Caisse d’Épargne and Banque Populaire (#1279).** Picsou requests a fresh access
  token if the current one could expire during an import. It keeps verified cookie
  changes even if the subsequent account read fails.
- **Session renewals (#1279).** Natixis Interépargne, Yomoni, American Express,
  BNP Paribas, Hello bank!, La Banque Postale and La Première Brique can now
  keep a verified session update after an import failure. The previous balances
  and history stay intact. The bank still decides when you need to sign in again.
- **Temporary outages (#1279).** Nine direct connectors can retry a scheduled read
  once after five seconds. Clicking Sync joins an active import. The retry never
  resubmits passwords or one-time codes. BoursoBank and Revolut avoid unnecessary
  sign-ins during outages. BNP Paribas and La Banque Postale tell you when an
  unreadable session requires a new login.
- **Fortuneo (#1125).** Picsou can find a PEA through the link to the real-time portfolio.
- **Recurring payments on phones (#1275).** The next due date and category fields
  fit side by side in the Add and Edit dialogs.
- **Scrolling (#1262).** Pages, dialogs, sidebars and tables still scroll with the
  keyboard, wheel, trackpad and touch. Hidden scrollbars no longer change the width
  of the content. Budget no longer scrolls the page behind the cash flow diagram.
- **Security dialogs (#1266).** Reopening an export or two-factor authentication
  dialog starts with empty fields. A previous download cannot close the new form.
  Recovery codes stay visible until you confirm you saved them.

### Security

- The Linux desktop app updates its GTK bindings to address
  [RUSTSEC-2024-0429](https://rustsec.org/advisories/RUSTSEC-2024-0429.html) (#1260).
- Picsou sends security headers on early HTTP rejections and prevents HTTP caches
  from storing MCP event streams. The server and desktop app also update their
  bundled SQLite and cryptography libraries (#1259).

## [1.3.11] — 2026-12-13

### Added

- **Archive import from the setup screen and export from Settings (API) (#865, #869).**
  `POST /api/setup/import-archive` restores an encrypted archive on a fresh instance (no account
  yet; Docker and desktop): the archive is checked and staged under `<data dir>/import-pending/`,
  the server restarts by itself and applies it before opening the database, and
  `GET /api/setup/status` reports `archiveImport` (`pending`, `done`, or `failed` with a code,
  the previous data kept; an unknown `COMMIT` result stops the start instead).
  `POST /api/admin/archive` (admin, passphrase and the same re-authentication as
  `/api/me/export`) downloads the archive of PostgreSQL or SQLite data.
  `PICSOU_ARCHIVE_MAX_UPLOAD_BYTES` bounds the upload (default 192 MiB).
- **Import an archive from the first setup screen, export one from Settings (#865, #870).** A
  secondary "I already use Picsou" button under the primary action of the desktop welcome and of
  the Docker wizard intro opens a dialog to restore an encrypted archive: choose the
  `.picsou-archive` file, enter its passphrase (at least 12 characters), follow the upload, then
  the restart until the server answers again, and land on the sign-in page with a summary of what
  was restored. Every error code has its own message and a failed import says the current data
  was left untouched. In Settings > Security, administrators get "Export an archive": passphrase
  with confirmation, a warning that the file holds the key protecting bank credentials and that
  the passphrase cannot be recovered, the same re-authentication as the data export (the desktop
  window stands for it without the password lock), and a download named by the server. The
  desktop quick-start account is pointed to the password lock when a password is needed. Not
  offered in demo mode.
- **Deferred-debit cards synced as one account show their last statement (#668).** On a card that
  Enable Banking publishes as a single account (Boursorama), the last statement debited becomes the
  card's payment due, and its debit on the current account is tagged as an internal transfer so it
  no longer counts as spending next to the card's purchases.
- **Interactive Brokers cash in the history (#1089).** With the Cash Report's Breakout by Day
  option (and its From Date and To Date fields) on the Flex Query, the trade history import
  stores each day's cash and the rebuilt past balances count it, so the curve no longer drops
  after a sale and meets today's balance.
- **Kraken exchange sync (#886).** Kraken, listed in Sync > Crypto exchanges but refused until now,
  connects with a read-only API key (the "Query Funds" permission) and secret. Spot balances and
  Kraken Earn balances (`DOT.S`, `XBT.M`...) sync as spot and staking positions, with Kraken's
  legacy asset codes (`XXBT`, `XETH`, `ZEUR`...) read as BTC, ETH, EUR.
- **"Follows the price of" on a holding (#1034).** On a PEA or securities line's detail sheet, a
  line without a price of its own (loyalty-bonus shares, an unquoted fund class) can be set to
  follow a listed instrument, by ISIN or ticker; the account's history is rebuilt with it. A
  co-owner sees the owner's choice read-only.
- **Price aliases: a line without a price of its own can follow another instrument (#1034).**
  `PUT /api/accounts/{id}/holdings/{ticker}/price-alias` records that a line (loyalty-bonus shares
  quoted under their own ISIN, an unquoted fund class) follows a listed instrument one to one. The
  instrument's price history is fetched, by ISIN when the target is an ISIN, and the PEA or
  securities account's history is rebuilt with it on the days it can draw, so the line no longer
  appears out of nowhere on the day of the sync. The screen to set it comes in a separate change.
- Sync supported Yomoni Suravenir life-insurance contracts and their holdings from the Sync page.

### Changed

- **Value charts fit their Y axis to the plotted range (#1165).** The net worth, account and goal
  history charts no longer start at zero: a portfolio moving between 56 500 € and 57 500 € over
  seven days now fills the chart. Charts with a range selector fit the selected range; the
  account-detail chart fits its whole history. A series that comes close to zero keeps its zero
  floor, and ticks closer together than a compact label can tell apart are written in full.
- **American Express logs in through a Firefox you drive, without Camoufox.** Akamai refuses the login of
  the Camoufox/Playwright browser (#604). The `amex-auth` sidecar now runs a plain Firefox with no
  automation attached, shown through VNC, and reads the session from its profile once the dashboard
  is open; the sync path is unchanged. `/initiate` and `/complete` are removed in favour of
  `/remote/start`, `/remote/status`, `/remote/cancel`, `/remote/forget` and a WebSocket
  `/remote/view`. The image moves to the Python base plus Mozilla's current Firefox release (not
  Debian's ESR, not pinned to a version) and TigerVNC, with an `amex-profiles` volume on `/data`
  that keeps AMEX's trusted-device cookie. Xvnc has no TCP listener, and Xvnc and Firefox do not
  inherit the sidecar's environment. Firefox runs under a root-owned policy that disables DevTools,
  `about:config` and file dialogs and only allows the American Express domains. The sidecar
  process is non-dumpable, so another process of its user cannot read its key, and it sits on its
  own internal and egress networks (an Egress NetworkPolicy in Helm that only allows DNS and
  public HTTPS). One live login at a time (a second member retries after the first); the AMEX session lasts about 6 hours,
  after which a new login is needed. Removing the connection asks the sidecar to delete the
  profile; if that fails, the backend retries at startup and daily until it is gone. Reward
  points are not refreshed by the new login; follow-up in #1088.
- Budget summaries and net worth history load faster on large ledgers. Assigning a category
  refreshes the transaction list and category detail once each when open.
- Large bank and CSV imports, property summaries, family dashboards and insurance
  histories take less time. Searching long transaction lists keeps typing responsive.
- Amount and rate fields no longer show example numbers that looked like prefilled values; the unit stays in the label.
- **Steadier progress bars.** Budget envelope and cash-flow bars animate only their width.
- **The recurring-payment form says which sign to use (#1217).** The amount field has no
  example number any more; a line under it now states that expenses are negative and income
  positive.
- **The Sync page lists "All current accounts" first.** The tab that hides or shows accounts (formerly "Accounts") now leads the connector list under every category, set apart from the connectors below by a separator, and is renamed "All current accounts" in English, French, German and Spanish. `?tab=visibility` still opens it.

### Fixed

- **Large round counts are plural in French and Spanish (#1144).** Counts such as 1 000 000
  imported transactions or sub-accounts showed the singular, because 20 strings used the
  bare key as their singular form.
- **A PayPal purchase no longer counts twice in the budget (#1160).** With PayPal linked through
  Enable Banking, a purchase funded from your bank account is on the PayPal account, with the
  merchant, and on the bank account as a PayPal Europe direct debit. The PayPal row now counts,
  and the bank's debit (or refund) is marked "Not in budget". A PayPal debit with no matching
  PayPal row keeps counting.
- **Profit and loss no longer disappears because of one contract (#1199).** A PER or assurance vie
  whose purchase cost is unknown is left out of the P&L instead of hiding it for every account, and
  the MCP `get_profit_and_loss` tool now defaults to the accounts that hold positions, so it no
  longer returns the net worth.
- **Property gain/loss on the Accounts page respects ownership share (#1203).** A co-owned property's cost basis is now weighted by your share, as its value already was, so it no longer shows a fake loss.
- **A flat history no longer draws a Y axis whose labels all read the same (#1216).** When the
  values differed only by rounding noise, the fitted axis drew ticks closer than any label could
  show; such a spread now counts as flat.
- **Immediate-debit card purchases no longer count twice in the budget (#667).** With Enable
  Banking or Caisse d'Epargne, each purchase on an immediate-debit card is also on its current
  account; only the current account's line now counts, when that account is synced in the same
  connection. The card's rows stay on its page, marked "Not in budget"; rows already stored are
  fixed on its next sync, and a category set on a card row no longer counts. If you had worked
  around the double count by categorising the current account's card lines as transfers, set
  them back to a spending category. Other rows kept out of the budget, such as those of an
  investment account, now show "Not in budget" instead of the CORUM Life "Inside the contract"
  label.
- **Deferred-debit cards an Enable Banking bank publishes statement by statement: one account per
  card (refs #668).** Some banks (observed: La Banque Postale) publish each monthly statement of a
  deferred-debit card as a separate card resource, so every statement became an account whose
  amount kept counting as a debt after the current account had paid it, and new accounts appeared
  each month. The statements of a card are now one card account: it owes only what is still to be
  debited, shows the last statement and its debit date, takes the card's name, and the monthly
  debit on the current account is tagged as an internal transfer so the purchases are not counted
  twice in the budget. Accounts created for earlier statements are merged into it.
- **A movement the bank renumbers is no longer imported again (#442).** Some banks give each
  transaction a reference that is its position in the answer (La Banque Postale `2026-11-30.1`,
  Caixa Geral `9__15`), so the same movement came back under a new reference on the next sync and
  was stored twice. Such references are no longer taken as ids: the movement is recognised by its
  date, amount and description, one for one. Banks with stable references are not affected.
  Duplicates imported before stay and can be deleted by hand.
- **Readable import errors.** A failed statement import on an account page and a failed Finary import now show a translated message instead of "Request failed with status code N".
- **Recurring payment detection now works on unenriched transactions.** When a transaction has no
  stored `merchant_label` or `counterparty` (such as imported or manual rows), detection falls back
  to the normalized `description` for both grouping and labeling, so recurring charges are detected
  and merged cleanly with enriched occurrences.
- **A bank movement re-described between syncs is no longer imported twice (#1096).** When
  Enable Banking or SimpleFIN sends a known movement again with a shorter or longer description,
  it is matched to the stored row by its bank id, date and amount. Copies imported before this
  fix stay and can be deleted by hand.
- **Clarified checking-balance additions and added a savings/transfers toggle in the cash-flow diagram.**
  When savings withdrawals or incoming transfers exceed savings deposits and outgoing transfers, the
  positive checking-balance sink is now labelled "Added to balance" ("Ajouté au solde") with a tooltip
  hint instead of "Unspent" ("Non dépensé"). A "Savings and transfers" switch in the Spending flow
  card header lets you hide savings and transfers client-side to inspect the budget income/expense
  flow on its own.
- **A share held under its ISIN is classified in the diversification (#1102).** A line whose
  ticker is its ISIN (a registered share, or a share no ticker could be found for), or whose
  ticker Yahoo does not know, stayed in "Lines to classify" for good, because its type was never
  recognised. Its type and sector now come from the listing Yahoo indexes under the ISIN, and its
  country from the ISIN itself. The
  lines already looked up are checked again after the next start.
- **Trade Republic buys and sales no longer inflate spending or income.** Both legs of imported
  Trade Republic trades are now booked under the `Investissement` transfer category instead of
  creating a separate `Investissement` expense category (`investissement-titres`), so trades stay
  out of cashflow spending and appear as investment savings or withdrawals in the flow diagram.
  Existing auto-categorized trade cash legs are migrated automatically while preserving manual
  overrides and any envelopes or rules referencing the legacy category.

## [1.3.10] — 2026-12-05

### Added

- **Transaction hook for automations (#721).** `POST /mcp/hooks/transactions` books a payment on
  a manual account with an access key that has the `transactions:write` scope, so an iOS Shortcut
  can record each card payment from a bank SMS or Apple Pay. The answer gives the category it
  got and how much of its envelope is used. A required idempotency key keeps a repeated trigger
  from booking the payment twice.
- **Import an archive into PostgreSQL (#865, #868).** `picsou import-archive <file> [--replace]`
  now restores an archive into a PostgreSQL database too: the target is migrated, then reloaded in
  one transaction and rolled back on any mismatch. Stop the app first (`docker compose stop app`),
  run the import as a one-off `docker compose run --rm -e PICSOU_ARCHIVE_PASSPHRASE app import-archive ...`,
  then start it. Full procedure: `docs/features/docker-desktop-archive.md`.
- **Crédit Mutuel livrets.** The CIC connector also logs in to Crédit Mutuel, whose site is the
  same platform: pick the bank on the login form of the **CIC / Crédit Mutuel (livrets)** tab. A
  "Livret Bleu" is read as a Livret A.
- **Interactive Brokers cash (#1089).** With the Cash Report section on the Flex Query (Base
  Currency Summary, Currency and Ending Cash), the account's cash in every currency counts in its
  balance and today's snapshot, and an account holding only cash is worth its cash. The balances
  reconstructed for past days still count the securities only; the snapshots of later syncs
  include the cash.
- **Interactive Brokers Flex Query setup guide.** The Interactive Brokers panel shows, connected
  or not, a collapsible step-by-step guide to the Flex Query sections, fields and delivery settings
  the sync reads.
- **Interactive Brokers trade history (#863).** With the Trades section and Date Opened (Account
  Information) on the Flex Query, each sync imports the purchases and sales since each account
  opened, a year per request, in the background, and rebuilds the account's past balances from
  them; later syncs add the new trades.

### Changed

- **A line with an ISIN is never priced through a ticker (#706).** When no ISIN source quotes it,
  it shows the bank's own value, or no price, instead of the price of the ticker it was mapped to,
  which could be another listing (#683). Lines without an ISIN and crypto keep their ticker. Last
  step of #698.
- Smooth out scrolling on the Dashboard holdings list and long transaction lists by removing `mix-blend-mode` from `Avatar`, enabling lazy async image decoding on avatars and logos, sharing a single `MutationObserver` in `useDarkTheme`, and applying `content-visibility: auto` and row memoization.

### Fixed

- **A synced Enable Banking cash or savings account can be kept by hand (#560).** Ticking Manual
  on an account Enable Banking lists but no longer refreshes keeps its last imported balance as the
  starting point: the deposits entered afterwards add to it, and the history no longer drops below
  zero.
- **Camoufox sidecar Docker builds no longer break on deleted IP-database releases.** The shared
  `sidecar-camoufox` image no longer downloads a third-party IP-location database at build time,
  and the Revolut sidecar now sets its locale (`fr-FR`) and timezone (`Europe/Paris`) explicitly
  just like American Express.
- **Interactive Brokers positions without Account ID.** A Flex Query whose Open Positions section
  did not export Account ID emptied the real account and filed every position under an "IBKR"
  account with no number. The positions now sync to the account of the statement they sit in, and
  that numberless account is emptied (worth zero, history kept) so it no longer counts twice; it
  can then be deleted.
- **La Banque Postale: the LDDS shown as "Livret de Développement Durable et Solidaire" no longer
  fails the sync.** The bank now spells the product out in full; the unknown label stopped every
  account from syncing with `UPSTREAM_FORMAT_CHANGED`. It is read as an LDDS again.
- **Natixis Interépargne: a PER managed by an insurer and held in managed allocation now syncs (#854).**
  The first sync failed with `UPSTREAM_FORMAT_CHANGED` when a plan held a "gestion pilotée"
  option: its funds are now imported as holdings. The plans are checked against the total of
  every internal account, which includes a PER an insurer manages, and a canceled demand
  without a detail no longer drops the whole operations history. Both the native Rust sidecar
  and the Python `natixis-auth` sidecar are fixed.
- **Securities history follows a line converted into another one.** A conversion (shares turned
  into a loyalty-bonus line under its own ISIN, for instance) reaches the ledger as two movements
  that are neither a purchase nor a sale, so the rebuilt PEA/CTO history kept the old line until
  today. It now ends the old line on the conversion day and, when the new line has prices, carries
  on under it.
- **Securities history no longer steps up on the day of the sync because of unlisted lines.** The
  rebuilt PEA/CTO history only counted the lines it had market prices for, so lines that have no
  price anywhere (unlisted shares, a loyalty-bonus line under its own ISIN) were missing from every
  past day and appeared at once in today's value. They now join the history at today's value, in
  proportion to the shares held each day. Days already drawn by an earlier version keep their
  figures; the cash pocket is still left out of past days.
- **Amundi and Bourse Direct behind an outbound proxy.** Their sidecars now hand `HTTPS_PROXY`
  (and `NO_PROXY`) to the browser at launch, so the API calls Playwright makes outside the page
  (Amundi positions, Bourse Direct accounts) go through the proxy like the page does instead of
  failing on DNS.

## [1.3.9] — 2026-12-04

### Changed

- **Faster Analysis tab loading.** Wealth pyramid, diversification, and projection no longer trigger unused instrument/CoinGecko logo lookups per account, and now batch holdings, coin registry, linked mortgage, and recurring-plan queries instead of querying per account.
- Speed up the Dashboard and Goals pages by batching goal progress, monthly contribution, and account valuation queries.
- **Faster app startup on Web and Desktop.** `/api/setup/status` now reads all setup and integration settings in one batched query, Desktop bootstrap issues session cookies directly when unlocked (removing a failing `/api/auth/refresh` round-trip), and the frontend prefetches setup status, session probe, and the landing dashboard chunk in parallel at boot.
- **Faster dashboard loading and instant range switching.** Changing the dashboard time range no longer reloads the whole dashboard into a skeleton; the default net-worth curve reuses the 12-month history already returned by `/api/dashboard`, avoids a duplicate `/api/accounts` request from holdings, and skips `/api/real-estate/summary` when no property or SCPI account is present.
- Improve typing, scrolling, and modal responsiveness across transaction lists and the categorization queue, and cache number and date formatters.
- Speed up application startup and market-price lookups by running maintenance tasks asynchronously after startup, deduplicating concurrent price and FX requests, caching CoinGecko logos, and tuning embedded SQLite startup and page cache settings.
- Batch `/api/history/pnl` and `/api/history/net-worth/intraday` database and price lookups across accounts, and enforce crypto-only isolation and case-insensitive snapshot keys in range P&L.
- Batch portfolio holdings loading into a single `/api/accounts/holdings` request across all investment and crypto accounts.
- Cap HTTP response compression to level 4 (`CompressionLevel::Precise(4)`) instead of Brotli's archival default (quality 11), and include `image/svg+xml` in compressible MIME types.
- Coalesce concurrent ISIN quote lookups via single-flight in `IsinPriceService`, run `PriceRead::prefetch` groups concurrently, warm read-path valuations across accounts in one batched pass (`valuation::prefetch_batch`), and reuse account response valuations inside goal progress calculation.
- Preload route JS chunks on navigation intent and lazy-load the What's New dialog with archived release notes to trim the initial frontend bundle.

### Fixed

- **Access key creation dialog.** Redesigned the create access key dialog and OAuth consent permission cards to hide raw technical scope slugs (`accounts:read`, `budget:rules-read`, etc.), replace the free-form expiration input with preset durations (7, 30, 60, 90 days, or never), improve card alignment and header/footer separation, and add one-click select-all / clear controls per permission group.
- **Custom simulation & multi-column form alignment:** Bottom-align inputs across multi-column form rows (custom simulation scenarios, CSV import mapping, property details) so wrapped labels on smaller screens never stagger adjacent inputs, lay out custom shock inputs in 2 columns below `sm`, 3 columns from `sm`, and 5 columns from `2xl`, and omit the static hint line under the custom scenario form while all fields are valid.
- Stack Enable Banking error banners vertically on narrow mobile screens and clarify restricted-mode scope in multi-member instances.
- Fixed foreign-currency linked mortgages not being converted to EUR in Real Estate summary and Wealth Pyramid LTV calculations.
- Fixed hidden accounts and child pockets leaking into Portfolio Diversification and global Upcoming Dividends forecasts.
- Fixed savings interest projections mixing EUR snapshots with native-currency movements on non-EUR savings accounts.
- Fix boolean `isManual` submission and validation error feedback in `AccountForm`, allow `0%` tax rate with `NumericInput` and error feedback in `SavingsConfigSection`, key account detail sub-sections on `account.id`, fetch full history on `ALL` charts without offering an empty `24H` tab, validate numeric input and show mutation errors in envelope and recurring forms, and avoid stale module-load dates or invalid `categoryId` queries.
- Fixed admin profile impersonation getting stuck after deleting or activating an impersonated managed member.
- Fixed privacy mode (`hideAmounts`) leaking SCPI share counts and Amex reward points/miles.
- Fixed Finary account-mapping dropdown omitting existing account balances inside native `<option>` labels.
- Refresh cached history, PnL, budget, goals, dividends, analysis, real-estate, family dashboard, and account transaction views after syncs, HomeBank imports, visibility toggles, goal overrides, peer-loan updates, and category edits, and reuse the shared live-priced holdings and categories queries inside the transaction modal.
- Prevented decimal overflow panics in wealth projections and added upper-bound validation on goal amounts.
- Fixed CSV trade imports rejecting rows where fees exceed the gross amount (preventing negative unit prices), validating `NUMERIC(20, 8)` bounds per row, and sanitizing invalid currency cells.
- Fixed a potential SQLite deadlock when deleting the last account of a CMES, CIC, Natixis, or Trade Republic connection concurrently with a connector login or disconnect.
- Fix holding price evolution range filtering on 7D/YTD, hide the empty 24H range and format short-range ticks on the accounts performance chart, invalidate caches after Finary sync and AI categorization, surface save/load errors in allocation/classification/goal-calendar forms, and localize the cash transaction category picker.
- Widen downstream PostgreSQL ticker columns (`holding_classification`, `security_profile`, `dividend_source`, `instrument_logo`, `price_snapshot`) to `VARCHAR(100)` to match `account_holding.ticker`, preventing HTTP 500 errors and weekly refresh starvation on long instrument slugs.
- Capitalize standalone goal detail and calendar labels across all locales, replace the truncated `obj.` prefix with the full localized label, and unify the year grid, calendar, and timeline month views with full month names, responsive columns, and visible monthly targets.
- **Holding insight block view.** Replaced the cramped single-row partition bar in the ETF Insight *Blocks* view with a responsive wrapping grid of proportional-fill cards so every country, sector, and holding stays readable inside the detail drawer and on mobile, and fixed slice palette colors in both *Blocks* and *Line* views.

### Security

- Enforce requisition ownership on Enable Banking OAuth callbacks, clear stored AI API keys when the AI base URL origin changes, and exclude independent family members' private records from admin diagnostic logs.
- Immediately invalidate OAuth2 and MCP access tokens upon connected-app revocation or authorization-code replay.

## [1.3.8] — 2026-12-02

### Added

- **Custom simulation scenario (#875).** Analysis → Simulations → Custom sets a shock per asset
  class, months without income, and the monthly savings and expenses to test any combination.
- **One-command MCP client setup:** Settings > API & apps now includes copy-ready one-command setup snippets for Claude Code, Codex, Antigravity, and Gemini CLI alongside the existing Claude Desktop (`mcp-remote`) JSON configuration, and pre-fills the newly created key right inside the one-time secret dialog.
- Surface the opt-in brand and bank logos toggle in **Settings → Appearance** (in addition to Budget → Manage), keeping remote logo fetching off by default for privacy.

### Changed

- **Side drawers and sentence-case headings:** Transaction details, unclassified holdings breakdowns, and admin diagnostic logs now open in responsive side drawers instead of wide modals, manual transaction deletion asks for confirmation, and section headings and labels across the app use consistent sentence case instead of all-caps.
- **Goals detail & actions**: replace the full-screen goal detail modal with a dedicated `/goals/:id` page combining Overview and Calendar tabs (with clickable linked accounts), harmonize savings goal cards with the `⋯` actions menu used by recurring plans, and link Dashboard goal summaries directly to `/goals/:id`.
- **Harmonized action menus, rule rows, and delete confirmations across Budget, Accounts, Sessions, and Members.** Envelopes now open their category spending view on click with Edit and Delete in the `⋯` menu; categorization rule rows use a cleaner aligned layout without the redundant `Auto` badge; recurring payments, categories, rules, account headers, and member rows share the same overflow menu pattern; and deleting recurring payments, categorization rules, or revoking all other sessions now asks for confirmation before running.
- **Uniform disconnect confirmation across all Sync connectors.** Disconnecting any browser-sidecar or brokerage/bank session (BoursoBank, DEGIRO, Fortuneo, Trade Republic, Revolut, BNP Paribas, Caisse d'Epargne, Banque Populaire, La Banque Postale, Amex, Amundi, Bourse Direct, CIC, CMES, CORUM, Natixis, Sofidy) now opens the same confirmation dialog, fixing one-click disconnects and reversed inline cards; also removes the duplicate exchange badge on Crypto exchanges and localizes the Enable Banking API diagnostics drawer in all four languages.
- **Holdings detail & actions**: replace the full-screen holding modal with a responsive side drawer (right on desktop, bottom on mobile) accessible from both the Dashboard and account detail pages, harmonize holding table row actions into a `⋯` menu, and require confirmation before deleting a holding.
- The embedded MCP server now serves both Streamable HTTP (`2025-11-25`) and legacy SSE simultaneously by default (`MCP_PROTOCOL=AUTO`), so modern clients (Claude Code, Codex, Antigravity, Gemini CLI, hosted connectors) work out of the box alongside existing `mcp-remote` and SSE clients.

### Fixed

- **Rule badge overflow in Budget > To categorize:** Long rule patterns now truncate cleanly inside the left column while keeping the `(+N)` match count visible, instead of overflowing over the amount, category selector, and action buttons.
- **Contributors ranking spacing:** Removed the negative top margin below the desktop column header in "All contributors" so the first row (rank #4) has the same spacing below the header border as every subsequent row below its divider.
- **Desktop**: center the main window inside the display work area on launch and bring the updated macOS app back to the foreground after installing an update.
- **Improved merchant brand matching, masked card cleanup, and avatar monograms.** Labels with parentheses or brackets (such as `Free (mobile)`) now match known brands and generate clean initials (`FM` instead of `F(`), and French bank `xxxx`-masked card numbers are stripped alongside `****` patterns.
- **Goal save errors, privacy-mode placeholders, and signed numeric inputs on iOS:** Saving a goal now displays an inline error alert if the request fails instead of failing silently; custom simulation placeholders mask detected savings and expenses when privacy mode is active; and signed numeric inputs (custom shocks and recurring amounts) allow entering minus signs on iOS keyboards.
- **Securities history no longer counts shares that left without a trade.** A reverse split or a
  conversion reaches the ledger as movements that are neither a purchase nor a sale, so the
  rebuilt PEA/CTO history kept valuing the old shares at the new line's price: after a large
  reverse split, a few hundred euros of shares were drawn as millions for every day since. The
  replay is now anchored to the holdings the account reports today, and shares it counts beyond
  them are left out of every past day.
- **Charts, goal calendar and family account labels fixed.** Multi-month charts no longer repeat
  the same month name on the X axis, and tooltips show the actual series label (unit price,
  position value, goal total, account balance, or gross/financial wealth) instead of always saying
  Net worth. Switching months in the goal calendar resets the side panel inputs to the selected
  month, the family dashboard translates account types instead of showing raw codes, and the goal
  deletion dialog names the goal being removed.

### Security

- **OAuth2 MCP rate limiting and SSO authorization check:** OAuth2 MCP bearer tokens now enforce the same `/mcp` request rate limit policy on a per-user budget (while API access keys keep separate per-key budgets), and `POST /oauth2/authorize` requests starting a new authorization enforce the same SSO session revalidation window as `GET`.

## [1.3.7] — 2026-12-01

### Added

- **Crowdfunding account type (#902).** Real-estate crowdfunding and crowdlending contracts
  (Bricks.co, business platforms) get their own account type, entered by hand for now. The
  wealth pyramid counts them as an alternative asset, not as real estate.
- **Settings → Sync (#910).** The connections page was only reachable from the account menu or a
  reconnect prompt. Settings now has a Sync tab that opens it, syncs every account at once and, for
  an administrator, sets the daily sync times. The connections page's Back link returns there.

### Changed

- **Budget → Manage: the AI behaviour settings line up with the rest of the page.** The behaviour
  menu and the confidence threshold lose their grey panel and its inset, and the threshold now sits
  under the menu instead of beside it.
- **Enable Banking asks each bank for its longest consent (#909).** A bank connection used to ask
  for 90 days of access, so you had to sign in to your bank again every three months. Picsou now
  asks for the length the bank grants, up to 180 days for most European banks.
- **Simulations: the drop reads at a glance.** Under "After the shock" the change shows an arrow,
  the amount and its share of today's wealth in parentheses, in red for a loss, like the net worth
  change on the dashboard. In the class and account breakdowns the lines the scenario moves are
  coloured, the others stay in black. The assumptions line under the result is gone. The scenario
  buttons say the shock in plain words, such as "Stocks down 20%", "2008 financial crisis" or
  "6 months without income".

## [1.3.6] — 2026-12-01

### Added

- **Simulations tab (#875).** Analysis → Simulations runs a what-if scenario on your current
  wealth: an equity crash, a 2008-like or 2020-like drawdown, rising rates, high inflation, a
  crypto crash or six months without income. It shows the net worth before and after the shock by
  asset class and by account, how long the recovery takes at your saving rate, and the new
  expected date of each savings goal. The assumptions sit next to the result, and nothing is saved.
- **MCP `upsert_holding` sets the average buy price.** The tool takes an optional
  `averageBuyIn` (per-unit cost basis in EUR, zero or more), so an agent can record the cost basis
  the P&L is computed from, as the holdings form does. Omitted, an existing holding keeps its cost
  basis.

### Changed

- **AI categorization works as soon as an AI is configured.** The separate switch in Budget →
  Manage is gone: once an administrator configures a provider, "Categorize with AI" appears in the
  Automate menu, and the AI settings row links to the configuration. Recategorize now says how
  many transactions it categorized, or that none could be, instead of showing nothing.
- **Contributors podium in three steps.** Each place on the podium is a little smaller and lower
  than the one before it, so second and third no longer look the same.
- **Goals: recurring plan cards match savings goal cards.** A monthly plan leads with its amount
  in large type and, when it has both dates, a gauge of how far through its schedule it is. The
  savings rate moved from a card that looked like one more plan to a line beside the section
  heading.

### Fixed

- **Enable Banking: adding a bank with many accounts no longer stops halfway (#920).** When you
  approved the connection in the bank's app, the phone's browser went to the background and the
  import stopped with nothing saved, for example N26 with its Spaces. It now runs to its end, as the
  other banks' logins already did.
- **MCP OAuth: `localhost` redirect URIs now work at `/oauth2/authorize`.** Dynamic client
  registration accepted `http://localhost:<port>/callback`, but authorization then answered
  `400 Bad Request`, so MCP clients that use `localhost` (such as Claude Code) could not connect.
  A `localhost` redirect is now matched like a loopback IP one: any port, same scheme, host, path
  and query.
- **Connecting Picsou to claude.ai works again (#980).** claude.ai asks for no scope when it
  connects, so the consent page had nothing to approve and the connection was refused. The consent
  page now offers the scopes the connector registered, and you choose which ones to grant.
- **Fortuneo: the session saved at login is complete.** The connector saved the browser session
  as soon as the login request fired, before Fortuneo's answer had been stored, so the first
  account sync was rejected as an expired session right after a successful login. It now waits
  for that answer and for the session to settle, and restores it before the bank's page starts.
- **Goals: an ended monthly plan says so, and the projection points at it.** A recurring
  investment whose end date has passed stopped counting without any sign on its card, so the
  projection showed 0 € a month and offered to create a new plan, which duplicated the old one.
  The card is now marked Ended, and when no plan is running the projection names the ended plan
  and opens it for editing. The form warns when an end date has already passed, and the goals
  page and the projection now agree on a plan's last month.

## [1.3.5] — 2026-12-01

### Added

- **Contributors page (#696).** Settings → System → About opens the list of everyone who
  contributed to Picsou: the top three on a podium, then the full ranking with commits, merged pull
  requests and lines changed. Each release refreshes it, and it loads with no request to GitHub.

### Changed

- **Consistent Back control on every sub-page (#918).** Sub-pages (`/accounts/:id`,
  `/goals/:id/calendar`, `/budget/spending/:categoryId`, `/settings/family`, `/admin`, `/sync`,
  `/login/mfa`) now share a top-left Back link above the page title — kept visible across loading,
  error, and not-found states — targeting the logical parent (or a validated caller path via
  `location.state.from`) instead of blind browser history. `ErrorScreen` now hides its history Back
  button when there is no prior in-app entry.
- **Fewer database queries on the busiest pages (#967, #978, #979, #981, #982, #983).** The
  dashboard and goals pages read each goal's balance history once instead of twice per account
  and month; the family dashboard values its shared accounts and goals in a few batched queries;
  the CORS and secure-cookie settings are cached instead of read on every request; recurring
  detection reads the member's series once per pass, outside the write transaction; category
  reads no longer open a write transaction; and duplicate indexes are dropped while the
  peer-loan transaction links gain the two indexes they lacked (PostgreSQL V162, SQLite V9).

### Fixed

- **Dates no longer shift by one day east of UTC.** The dashboard P&L ranges and the default date
  of a new transaction, peer loan, peer-loan repayment and the goals page "today" were serialised
  in UTC, so after local midnight in France they landed on the previous day. They now use the
  local calendar date.
- **Desktop webview navigation guard, port-scoped IPC capabilities, and splash CSP.** The Tauri
  main window now enforces an `on_navigation` guard that keeps in-frame navigations on the bundled
  loading/error origin, the exact loopback port bound by the embedded backend, and `https://` pages
  (sign-in and consent flows that return to the app), and denies other loopback ports and schemes. Remote IPC capabilities for
  the updater and Enable Banking are now registered at runtime for that bound loopback port instead
  of wildcard `http://127.0.0.1:*`, and the splash stylesheet moved out of `desktop/ui/index.html`
  into `desktop/ui/style.css` so `tauri.conf.json` drops `'unsafe-inline'` from its CSP.
- **DEGIRO: FX conversion for non-EUR holdings and foreign cash pockets.** DEGIRO sync now
  captures each security's trading currency (handling `GBp` / `GBX` London pence as `GBP / 100`)
  and every non-zero cash pocket, prefetches FX rates before opening the database transaction,
  converts prices and cash balances to EUR with `quote_currency = "EUR"`, and fails the sync
  instead of writing unconverted amounts if any required FX rate is unavailable.
- **CSV statement import no longer blocks the database on exchange rates.** The import of a
  statement into a non-EUR manual account asks the rates it needs before it opens its write
  transaction, so a slow rate provider no longer stalls every other write on SQLite.
- **No more unique-key failures on concurrent price and balance snapshots.** Price refreshes,
  history backfills, syncs and the daily snapshot job write the day's row with one atomic
  statement, so two writers of the same day no longer abort each other (a failed sync on
  PostgreSQL).
- **OAuth2 connected-app revocation, username changes, and member deletion.** Revoking a connected
  app in Settings → Connected apps now removes its stored OAuth2 consent so the client must obtain
  interactive consent again to reconnect. Changing a username now moves the user's OAuth2
  authorizations and consents to the new username in the same transaction, and deleting a family
  member removes their OAuth2 authorizations and consents so another member cannot inherit them.
- **Enable Banking: no immediate second call after a failed sync.** The automatic retry step leaves
  a requisition alone for 30 minutes after it failed, so one sync run no longer calls the bank twice
  for it and spends its daily PSD2 quota.
- **BoursoBank (native): movement window on the app's day.** The native BoursoBank connector
  computes "today" in `APP_TIMEZONE` instead of the container's time zone, so a sync just after
  midnight in Paris no longer misses the day's movements on a UTC host.
- **Admin forms keep unsaved edits across background refetches.** The Enable Banking and Security
  sections on `/admin` no longer reset dirty inputs when `['admin', 'settings']` refetches (on
  reconnect, 60 s staleness, keypair updates, or sibling saves); they now sync incoming settings
  only when pristine and reset explicitly after a successful save or CORS reload from environment.
- **Savings interest projection: current-quinzaine deposits and non-negative accrual.** Yearly
  interest projections on French savings books (*livrets*) now include deposits dated on or before
  the projection date in future quinzaines, exclude movements dated after the projection date, and
  floor per-quinzaine interest-bearing capital at zero so same-quinzaine withdrawals never accrue
  negative interest.
- **Backend security hardening (AI test redirects, multi-header `X-Forwarded-For`, secret key file
  permissions).** `POST /api/admin/settings/ai/test` now uses the non-redirecting AI HTTP client so
  `x-api-key` and `Authorization` headers cannot be forwarded on `3xx` redirects; trusted-proxy
  client IP resolution now walks all `X-Forwarded-For` header values right to left; and Enable
  Banking private keys and setup-generated crypto keys are now created directly with mode `0600` on
  Unix while surfacing permission errors instead of discarding them.
- **Budget totals in euros for foreign-currency transactions.** Envelopes, cashflow, flow, spending,
  allocation and recurring detection convert a USD (or any non-EUR) transaction to euros instead of
  adding it 1:1 to euro amounts.
- **Trade Republic: fail closed on partial sub-account failures and keep WebSocket fragments across Ping/Pong.**
  Securities accounts with multiple `secAccNo` sub-portfolios no longer overwrite existing holdings
  and balances with a partial snapshot when one sub-account errors or times out, and `TR Crypto` is
  kept untouched unless every `default` sub-account answered cleanly. The Trade Republic WebSocket
  client also handles `Ping`/`Pong` control frames inside the fragmentation loop per RFC 6455 §5.4
  instead of dropping in-progress fragmented portfolio messages.
- **Hardened MFA verification and credential-change throttling.** `mfa_challenge_token` now carries
  the user's `token_version` and `POST /api/auth/mfa/verify` rejects challenges when the account is
  deactivated or `token_version` has changed (e.g. after a password change or admin recovery).
  `mfa/verify`, `mfa/enroll/init`, and `PUT /api/desktop/lock` now throttle per user (with an
  additional per-IP cap on `mfa/verify`), and `mfa/enroll/verify`, `mfa/disable`,
  `mfa/recovery-codes/regenerate`, and `POST /api/auth/change-password` are rate-limited per user.
- **DEGIRO (Python sidecar): currencies and foreign cash.** The `degiro-auth` sidecar used when
  native sidecars are off now reports each position's currency and every non-zero cash pocket, so
  the backend converts USD, GBp or CHF holdings to euros instead of counting them 1:1, and it
  refuses a portfolio whose position currency it cannot identify.
- **Member deletion with a Revolut connection.** Deleting a family member who had connected Revolut
  failed with a foreign-key error because `revolut_session.member_id` lacked `ON DELETE CASCADE`;
  paired PostgreSQL (`V161`) and SQLite (`V8`) migrations now cascade the session on member deletion.
- **Silent token refresh on bank connector logins and account security routes.** An expired access
  token during a bank connector sign-in (`/*/auth/*`) or an authenticated `/auth/*` call (2FA
  settings, active sessions, username change) now silently refreshes and retries instead of failing
  with 401, and queued concurrent requests reject cleanly instead of hanging when a refresh fails.
- **Docker Compose hardening, database isolation, and container health checks.** Isolated
  PostgreSQL onto an internal `db-net` bridge shared only with `app`, added a `pg_isready`
  health check on `db` with `condition: service_healthy`, added `init: true` to `revolut-auth`
  to reap orphaned browser children, applied `cap_drop: ["ALL"]`, `no-new-privileges:true`, and
  memory limits (`512m` for `app`, `1g` for browser sidecars, `256m` for Python sidecars) across
  both Compose files, and added `HEALTHCHECK` instructions to `services/base/Dockerfile` and
  `docker/Dockerfile.demo`.
- **Ownership splits: non-admin owners can no longer add new members.** `PUT /api/accounts/{id}/ownership`
  now enforces on the server that a non-admin owner may only keep, remove, or re-weight members
  already in the split (plus themselves); submitting any new member ID returns `403 Forbidden`
  before looking up the member.
- **Persistent-token secret verification.** The 2FA trusted-device check, logout revocation,
  SSO timestamp lookup, persistent-cookie detection, and current-session matching now verify the
  secret token hash of `persistent_token` in constant time (accepting the previous hash only
  within the rotation grace window) instead of trusting the public `series_id` alone.
- **OAuth2 dynamic client registration: reject unsafe `redirect_uris` and bound count and length.**
  `POST /oauth2/register` now rejects `redirect_uris` entries containing commas, whitespace, or
  control characters so comma-delimited storage round-trips identically without bypassing the
  RFC 8252 `https://` / loopback restriction (percent-encoded commas such as `%2C` remain allowed),
  and caps registrations at 10 URIs and 512 bytes per URI (keeping the 1000-unit combined cap).
- **Keyboard focus ring visible on buttons, inputs, switches, checkboxes, and selects.** Removed
  Tailwind `outline-none`, resting shadows, and one-off focus-ring overrides on core interactive UI
  primitives and custom controls so the centralized `:focus-visible` outline in `index.css` stays
  visible without double rings in Tailwind CSS v4.
- **Manual transaction currency default and multi-currency ledger balances.** Adding a manual
  transaction without an explicit currency now inherits the account's currency instead of defaulting
  to `EUR`, and manual ledger balance recalculation converts foreign-currency transactions into the
  account's currency (returning HTTP 422 if a required FX rate is unavailable) so balances and
  reconstructed snapshots stay aligned.
- **Admin identity and impersonation checks.** Deleting a member, managing personal MCP access
  keys (list, revoke, and creation rate-limiting), geocoding rate-limiting, and admin settings
  integration checks now use the authenticated user's own member ID rather than any `?memberId=`
  override; `?memberId=` impersonation now refuses all `ADMIN` users (including unactivated peer
  admins during `ADMIN_RECOVERY_ENABLED=true`), non-managed users, and users with a password set;
  and `Auth::is_admin()` now requires a session authentication method.
- **Categorization rule picker preview synchronization.** The rule word picker now fetches its
  matching-transaction preview through a keyed TanStack Query with request cancellation, clears
  stale preview rows on token or match-mode edits, and disables rule confirmation while edits are
  debouncing or a preview is loading so stale transaction IDs cannot be submitted.
- **Chart contrast, dark-mode scrollbars, and reduced motion.** Light-mode chart series
  (`--chart-1..5`), destructive button/banner tints, and muted chart/liability labels now meet
  WCAG contrast floors, dark-mode scrollbars and the property chart cost-basis label follow theme
  tokens, and the dividends carousel switches from smooth to instant scrolling when
  `prefers-reduced-motion` is enabled.
- **Goals: monthly progress on co-owned accounts.** A savings goal linked to a co-owned property,
  SCPI or loan now counts only the member's ownership share in the monthly actuals, the average
  monthly contribution and the on-track verdict, matching the current total it is compared with.

- **Foreign-currency loans: EUR valuation.** A `LOAN` account kept in another currency (USD,
  CHF, GBP…) is now converted to EUR in net worth, balance snapshots, the dashboard's monthly
  payments and their total. Its repaid percentage is computed in the loan's own currency, so an
  exchange rate no longer shows fake repayment on day one.
- **BNP Paribas: transaction deduplication on re-sync and Enable Banking migration.** Stored BNP
  Paribas sidecar transactions (`bnp:` keys) are now recognised by the shared sidecar key predicate
  alongside BoursoBank and Revolut, stopping distinct same-day BNP operations from being dropped on
  re-sync and preventing duplicate rows when syncing the same account through Enable Banking.
- **First-launch setup wizard completion and reduced-motion intro.** The Done step now stays
  mounted after `POST /api/setup/complete` flips setup status to complete so auto-login, the
  summary, and the dashboard button can finish instead of bouncing prematurely to `/`; direct
  visits to `/setup/done` after setup still redirect to `/`. With `prefers-reduced-motion: reduce`,
  the greeting now renders statically and advances automatically to the welcome step instead of
  stalling on a blank screen.
- **Helm chart hardening and Compose alignment.** Fixed a render panic in `migration-job.yaml` when
  `app.podLabels` is set to `null`, added `seccompProfile: RuntimeDefault` and
  `capabilities.drop: [ALL]` to the `app`, `migrate`, and `test-health` pods, enabled
  `shareProcessNamespace: true` on `revolut-auth` to reap orphaned Camoufox processes, and added
  `sidecars.lbp-auth.env.LBP_EXTRA_CDN_HOSTS` to eliminate values drift with Compose.
- **Keyboard navigation, accessible names, and tab semantics.** Account cards, nested pockets,
  dashboard goal cards, holding rows, and admin call-log rows are now operable via keyboard;
  icon-only action buttons and mobile bottom-bar links carry localized `aria-label` attributes
  (CI guards `<Button size="icon…">` buttons); and custom `role="tablist"` bars now implement roving `tabIndex`, arrow/Home/End
  navigation, and `role="tabpanel"` associations.
- **Dashboard polling, cache invalidations, and lazy-loaded modals and sync tabs.** Visiting the dashboard no longer mounts `SyncAllModal` while closed (avoiding ~25 eager provider status requests and background polls per minute) while still keeping it mounted until any in-modal sync finishes; `useProviderStatus` and `useTrSessionStatus` no longer invalidate cached views on mount for already-completed syncs; `SyncAllModal`, `AddAccountModal`, and the 28 `/sync` tabs now load lazily; and `PriceFreshnessDot` shares one 30-second clock across live rows and uses the root tooltip provider.
- **Account edits and cache refresh after manual changes.** Adding, editing or deleting manual
  transactions, balance snapshots, holdings, accounts, or loan/property/SCPI/ownership metadata now
  refreshes the account list, dashboard, history, P&L, budget, analysis, goals and dividend views
  immediately instead of showing stale figures until cache expiry. Editing an account no longer
  resets unsaved form fields on background price refetches, non-holding accounts no longer poll
  holdings, and invalid `/accounts/:id` routes no longer fire `NaN` position requests.
- **Desktop and backend crate version alignment.** Aligned `desktop/src-tauri` and `backend-rs`
  crate versions with `frontend/package.json` (`1.3.4`), passed `VITE_APP_VERSION` to the desktop
  release SPA build so in-app version reporting matches the release tag, and enforced version
  alignment in CI and `make release` so local `make desktop` builds no longer trip the downgrade
  guard on newer databases.
- **Full-bleed app icon on macOS 26 and later.** The desktop app now ships an Icon Composer icon
  (`Assets.car`), so the Dock and Finder show the green tile edge to edge instead of placing the
  old icon inside a grey frame. Earlier macOS versions keep using `icon.icns`.
- **Frontend chart dates, Sync tab navigation, and keyboard/storage edge cases.** Charts, loan
  cards, property cards, and realized P&L dates now parse date-only values at local midnight so
  months no longer shift backward west of UTC; `/sync` now follows URL `?tab=` and callback
  changes while mounted; external OAuth redirects validate the `http(s):` scheme; corrupted
  `sessionStorage` auth state recovers cleanly; Space on a transaction row no longer scrolls the
  page; and the Vite `/mcp` dev proxy is registered under `server.proxy`.
- **Design token conformance, contrast, and auth headings.** Standardized status badges and labels
  on WCAG AA emerald/destructive tokens with dark-mode variants (removing low-contrast greens,
  emerald progress overrides, and yellow/orange/violet/purple chrome), restored Ledger Ink on
  balances, targets, and limits previously rendered in Quiet Slate, removed resting shadows on
  non-floating controls and cards, gave `/login`, `/login/mfa`, and `/activate` proper `<h1>`
  landmarks while keeping `CardTitle` at 1rem, and fixed malformed `.5` spinner/icon classes.

### Security

- **Container supply-chain pinning and demo HTTP security headers.** `services/base/pin_camoufox.py`
  now pins `GeoLite2-City.mmdb` to a fixed release tag and `DefaultAddons` to versioned AMO XPI URLs,
  verifying SHA-256 digests on Camoufox (`x86_64`/`arm64`), GeoLite, and addons before extraction or
  installation. Base images in `docker/Dockerfile` and `docker/Dockerfile.demo` plus third-party
  images in `docker/docker-compose.yml` are pinned by version and multi-arch SHA-256 digest.
  `docker/Dockerfile.demo` disables nginx `server_tokens` and emits the same HTTP security headers as
  the main app (`Content-Security-Policy`, `X-Content-Type-Options`, `X-XSS-Protection`,
  `X-Frame-Options`, `Referrer-Policy`, `Permissions-Policy`) across all locations and error responses.

## [1.3.4] — 2026-11-30

### Added

- **Encrypted archive to move an instance between Docker and the desktop app.**
  `picsou export-archive <out>` packs a PostgreSQL or SQLite instance (database, encryption key,
  Enable Banking key) into one file sealed with AES-256-GCM under a passphrase from
  `PICSOU_ARCHIVE_PASSPHRASE`, and `picsou import-archive <in> [--replace]` restores it into a
  SQLite database with the app stopped. The import checks the archived database in a staging
  directory first, then moves any previous data to `backups/`, and puts it back if a step fails.
  First step of #865: importing into PostgreSQL is not supported yet.
- **Favourite accounts on the dashboard (#805).** A Pin to dashboard button on an account page
  adds a compact card for that account to your dashboard: its balance and, for an account with
  holdings, its performance over the selected period. Pins are yours alone, shared accounts
  included, and change no total.

### Changed

- App icon, favicon and home-screen icons use the emerald coin.
- **Projection: no source note under a set monthly contribution.** The line saying the monthly
  contributions come from "Monthly investment" goals now shows only at 0 €, with its link to create
  one.
- **What's new: a link to each release on GitHub.** Each version in the What's new dialog links to
  its full release notes on GitHub, the sidebar card shows up to three lines of the summary, and the
  1.3.3 highlights list more of its changes.

## [1.3.3] — 2026-11-29

### Added

- **Restore a deleted account (#751).** Settings → Profile & Account lists your deleted accounts
  with a Restore button. A restored account comes back with its balance history, transactions,
  holdings and shares, and the next sync updates it again. A restore is refused when a live account
  with the same provider identifier or the same IBAN and currency exists. A connection removed with
  the account, a loan link or an SCPI fund link must be set up again.
- **Daily sync times on the admin page (#756).** The admin picks one to four times a day for the
  daily bank sync, in `APP_TIMEZONE`. The default stays a single 08:00 sync, and a change applies
  without a restart. Balance snapshots still run once a day, right after the first sync. To stay
  within the PSD2 quota, the bank sync runs at most four times per local day, the startup sync
  included.
- **Accounts page: balance history chart for checking and savings filters (#807).** On `/accounts`,
  selecting the Checking or Savings filter now displays the summed balance history of the filtered
  accounts over the selected period (`7D` to `ALL`, reusing `NetWorthChart`, `TimeRangeSelector`,
  and the existing history snapshots) instead of hiding the chart, with full privacy-mode masking.
- **Reference currency from the backend (#849, first step).** Totals, charts and Budget figures
  no longer hard-code EUR: they use the reference currency `GET /api/setup/status` reports. It is
  still EUR on every instance, so nothing changes on screen yet; choosing another one comes with
  the valuation and FX steps.
- **Banque Populaire: Livret d'Epargne Populaire (LEP).** A Livret d'Epargne Populaire (`3/27`)
  at Banque Populaire is now imported with its balance and transactions, like a Livret A or PEL,
  as a provisional kind (an unreadable synthesis entry is listed in `unsupported` rather than
  failing the sync, and a failed transactions read still imports the balance without transactions
  except on session expiration, where a 401 after replay ends the sync with `SESSION_EXPIRED`
  without importing the balance). If you created a LEP by hand, delete or archive it first so net
  worth does not count it twice. See [Banque Populaire sync](docs/features/banque-populaire.md).
- **BoursoBank: skipped accounts in the Sync tab (#632).** A PER whose page could not be read now
  shows by name with the date of the values it keeps, and accounts BoursoBank aggregates from other
  banks show as a count. A sync whose only BoursoBank account is an unreadable PER now succeeds instead
  of failing.
- **Explainable and actionable unclassified diversification amounts.** In Analysis → Diversification,
  the overall "unclassified" badge and each dimension's (Sectors, Regions) unclassified badge are
  now buttons that open a breakdown dialog listing every contributing position (including funds
  below the 50 % published-composition floor) with its ticker/ISIN, account, unclassified amount
  and share of the holding, reason (`NO_PROFILE`, `LOOKUP_FAILED`, `NO_DATA`, or
  `INCOMPLETE_COMPOSITION`), and a direct "Classify" button wired to the holding classification
  modal for `NO_PROFILE`, `LOOKUP_FAILED`, and `NO_DATA` rows on member-owned accounts (while
  `INCOMPLETE_COMPOSITION` rows show a short explanation instead of overwriting the ETF's partial
  composition). Each axis's `unclassifiedValueEur` equals the exact sum of its listed positions'
  rounded amounts, and demo mode reflects saved classifications immediately.
- **Projection monthly inflow source explanation and detected investment suggestion.** In Analysis →
  Projection, the monthly contributions card now explains that the figure comes from monthly
  investment goals and links directly to creating one when at 0 €. When no recurring plan is set
  (or the configured total is significantly below recent activity), the backend estimates net
  external monthly inflows into investment and dedicated broker cash accounts as the median of
  active months across the last 6 rolling months (current month included when positive, requiring
  activity in at least 2 of the last 3 months, excluding internal transfers, trade executions,
  dividends, and interest, deducting card spend on broker cash accounts, and rounding to the
  nearest 10 €) and offers a one-click suggestion that opens a prefilled monthly investment goal
  without ever auto-injecting detected amounts into the projection.

### Changed

- **Emerald visual identity, two-family typography, coin wordmark, and aligned sidebar navigation.**
  Replaced the previous blue palette across all interactive chrome (buttons, active tabs, focus
  rings, sidebar primary tokens, and hardcoded blue chrome utilities) with Emerald (`#0B6B4F` with
  white ink in light mode; `#49C89B` with `#062A1F` Forest ink in dark mode), preserving pure
  neutral surfaces and WCAG AA/AAA contrast. Adopted two locally bundled variable fonts (SIL OFL,
  zero external CDN requests): **Libre Franklin** for the wordmark and all headings (`h1`–`h3`,
  `PageHeader`, card/dialog/sheet/section titles) and **DM Sans** for body copy, tabular amounts,
  controls, tables, and charts. Replaced the text brand mark and legacy white logos with the
  vector coin wordmark (`picsou-wordmark.svg`, redrawn in Libre Franklin) following light and dark
  themes, and aligned the top of the first desktop sidebar tab flush with the first card below
  `PageHeader` using shared CSS layout tokens.
- **Single essential-expense suggestion in the allocation targets dialog.** The "My allocation
  targets" modal now shows one suggestion instead of two: the estimate derived from observed
  months (rounded to the euro) is used first for both suggestions and empty-field prefilling, with
  confirmed Budget recurring expenses kept strictly as a fallback when no estimate is available.
  The suggestion sits on a single row with a right-aligned text "Use" link and hides whenever the
  field already matches to the nearest euro.
- **Consistent colour coding for positive and negative signed amounts.** Positive signed flows and
  variations (such as the "Upcoming (30 d)" card, upcoming capital income — total and individual
  dividend rows — net cycle balance, P&L, gains, and incoming transactions) now use the same WCAG AA
  Growth Green (`text-emerald-700 dark:text-emerald-400`) through a single shared helper
  (`signedAmountClass` / `<CurrencyDisplay colorBySign />`), paired with Alert Red
  (`text-destructive`) for negative variations while zero amounts, balances, totals, targets, and
  limits stay in neutral Ledger Ink.

### Fixed

- **Chromium connectors start in the Linux AppImage (#867).** The bundled Python no longer
  inherits the `PYTHONHOME` the AppImage launcher exports, so the Chromium download and the
  Chromium sidecars (Corum, Amundi, Caisse d'Epargne, …) start instead of failing with
  "No module named 'encodings'".
- **Natixis Interépargne: support multi-company e-mail logins with optional company number (#637).**
  When an e-mail address is linked to multiple companies at Natixis Interépargne
  (`PASSWORD_COMPANY_NUMBER`), the login form now offers an optional numeric company number field
  that both the native Rust sidecar and the Python `natixis-auth` sidecar send as a JSON integer on
  the follow-up `/auth/v1/authenticationModes/search` call, unblocking password + SMS/e-mail/voice
  authentication instead of failing with `MFA_TYPE_UNSUPPORTED`.
- **Card lines with a masked card number no longer get a single-digit merchant label (#827).**
  Masked card numbers (such as `123456******7` on Caisse d'Epargne statements) are now stripped
  before unwrapping payment-processor prefixes (`PAYPAL *…`, `SUMUP *…`), so the card mask's last
  `*` is no longer taken for a processor separator. Running "Re-categorize" recomputes the merchant
  label and brand match for existing uncategorized lines without a migration.
- **Caisse d'Epargne / Banque Populaire: a current account without a `contractPfmId` no longer fails the whole sync (#859).**
  A family-1 current account carrying an explicit `identification.contractPfmId: null` is now listed in
  `unsupported` (keyed by `contract:<contractId.id>`, with its cards skipped) so every other account
  imports normally; a missing `contractPfmId` key or a malformed non-null id still fails loudly.
  Synthesis parse errors now also log the failing field path (with no account data) before returning
  `UPSTREAM_FORMAT_CHANGED`.
- **Interactive Brokers is now found when searching "ibkr", and both connector pickers search the same text (#876).** The Sync page and the "Add account" modal now share one connector catalog and search across each connector's label, description, and keywords (including `ibkr`, `boursorama`, `transferwise`, `amex`, and `lbp`). The README brokerage section also lists every shipped broker (Trade Republic, Bourse Direct, DEGIRO, and Interactive Brokers / IBKR).
- **Fortuneo: sign-in no longer stalls behind the cookie banner.** When the consent banner appeared after
  the login form, it covered the "Connexion" button and the sign-in timed out. The banner is now dismissed
  again before the click, with Enter as a fallback.
- **Hidden accounts no longer count in the essential-expense estimate.** A current account synced
  twice, with one copy hidden, counted every debit twice.
- **Hidden accounts no longer fill the categorization queue.** Their rows count nowhere in the
  budget, yet they still showed in the "to categorize" list and its counts, were sent to the AI
  categorization job, and were counted by the rule preview and "Apply rules". A bank account synced
  by two connectors, one copy hidden, no longer adds its rows to the queue twice. Hiding or showing
  an account now refreshes the budget pages and the queue right away (#838).
- **Crédit Mutuel Épargne Salariale and Natixis fund codes are no longer sent to Yahoo Finance.**
  The holdings page still asked live prices for their `CMES-` and `NATIXIS-` codes, and the weekly
  dividend pass asked their dividends, which only got a 404 each time. Neither asks for them now.
- **An expired BoursoBank session asks for a new login with the in-process connector.** BoursoBank
  sends an expired session to its logout page, then to another domain, and the connector answered
  "BoursoBank changed its pages" for good. It now reads that redirect as an expired session, so
  Picsou logs in again with saved credentials or asks you to.
- **CIC logins confirmed on the phone go through with the in-process connector.** CIC closes an
  idle connection just as the next confirmation check goes out on it, and that one failed check
  withdrew the login as "CIC is temporarily unavailable". The check (and its withdrawal) is now
  sent again once on a fresh connection, for CIC and Crédit Mutuel Épargne Salariale alike.
- **Unclassified amounts and wrong synthetic-ETF exposure in Analysis → Diversification.**
  - Summed distinct raw sub-sector/country labels mapping to the same canonical key while never
    summing identical raw labels: known Boursorama 2-way French sector collisions (`Biens de
    consommation cycliques`, `Finance`) are disambiguated against justETF's top-4 sectors by
    closest weight or routed to `other`, unrecognized labels are logged at debug level, and
    frontend country labels fall back to `Intl.DisplayNames` in the active language.
  - Placed top-N ETF composition tails (`50 % ≤ sum < 99 %`, or any `≥ 50 %` distribution carrying
    an explicit `other` slice from the source) into a classified `other` (`Autres` / `Others`)
    slice excluded from the Herfindahl / effective-position score, normalized near-complete
    distributions (`≥ 99 %` with no explicit `other`, or `> 100 %` overshoot) to 100 %, left `< 50 %`
    remainders unclassified to avoid masking broken scrapes, and aligned the legend and drill-down
    percentage for merged `Others` slices.
  - Detected synthetic ETFs whose Boursorama page exposes the physical swap substitution/collateral
    basket instead of the tracked index (for example BNP Easy STOXX Europe 600 showing 53 %
    financials and no UK/Switzerland), replacing it with an exact broad-index physical proxy ETF
    (rejecting sector, regional, exclusion, factor, and thematic sub-indices) or justETF's index
    breakdown — and dropping the substitution basket with a warning if neither is available.
  - Restored directly held stock country resolution from valid ISIN prefixes (skipping Boursorama
    when an ISIN is already known, including supranational `XS…` codes) and Boursorama's quote page
    (`fv_code_isin`), forwarded persisted `security_profile.isin` on `/api/securities/{ticker}/insight`,
    allowed raw-ISIN funds unknown to Yahoo to resolve through ETF composition providers, excluded
    registered crypto coins held in brokerage accounts from equity diversification, prioritized
    never-fetched profiles ahead of expired `OK` rows while preserving `OK` profiles on 429/network
    errors, and scheduled an atomic, staggered one-time startup recheck of incomplete profiles.
- **Past values priced through a wrong ticker are corrected.** At the next start, the past daily
  values of accounts holding a line by ISIN are recomputed from the ISIN's daily prices on the
  days its old ticker named another listing, such as the BoursoBank PEA inflated by about
  30 000 EUR (#683, #705). Values entered by hand are never changed.

## [1.3.2] — 2026-11-26

### Added

- **Analysis allocation targets prefill from recurring expenses.** In the "My allocation targets"
  dialog, the compulsory monthly expenses field now prefills (rounded to the euro, without
  auto-saving) from the monthly total of active confirmed recurring expenses known in Budget, with
  a provenance hint; when a value is already saved and differs, a discreet inline suggestion offers
  to apply it.
- **French life-insurance companies in the manual account provider picker (#798).** When adding or
  editing a manual assurance vie or PER account, the provider field now suggests the main French
  insurers (CNP Assurances, Suravenir, Groupama, Abeille Assurances, Generali, Spirica, AXA,
  Allianz, Predica, Cardif, Sogecap, MACIF, MAIF, Apicil, SwissLife, AG2R La Mondiale) so
  hand-entered contracts can pick their insurer without requiring bank sync.
- **In-window Desktop update banner and check.** Picsou Desktop now surfaces available updates
  directly in the main window with a dismissible top banner (remembered per version) and wires the
  Settings → System "Check for updates" button to the Tauri updater, showing either "Up to date"
  or the available version with a direct Install button.

### Changed

- **Cleaner signed performance figures in chart tooltips and holding summaries.** Removed the
  redundant "Plus ou moins-value" / "Gain / Loss" visible label beside signed, color-coded
  performance amounts in the `NetWorthChart` tooltip and the holding detail modal's position
  summary, keeping a screen-reader-only performance label for accessibility and removing the
  unused `dashboard.gainLoss` translation key from all locales. Where a label is still needed (the
  Accounts page chart title, the holdings table columns and the Excel export columns), it now reads
  "Gain" ("Gewinn", "Ganancia").
- **Settings → System → About no longer shows a duplicate "What's new" button.** Release notes
  remain accessible from the sidebar "Discover Picsou" card, leaving the About footer with only
  update controls and the GitHub link.
- **Price history by ISIN.** A holding that carries an ISIN now has its daily history recorded
  under the ISIN from the ISIN sources (justETF, Yahoo on the reference listing, Boursorama), and
  the holding chart, the range P&L and the 24H chart read it. On the 24H chart such a line stays
  flat at its current value (ISIN quote first, else the bank's value) instead of following the
  hourly series of a ticker that may name another listing (#702).
- **Manual entries and CSV imports keep the ISIN.** A buy or sell entered by ISIN, by hand or in
  a CSV import, now keeps the ISIN on its line and is priced by it, instead of only through the
  ticker it resolved to. Manual lines stored under a ticker whose ISIN is known are linked to it
  at startup (#703).

### Fixed

- **Trade Republic PEA imported as a single account (#804).** When Trade Republic session claims
  list several `sec` or `cash` entries under `tax_wrapper_fr`, the connector now consolidates all
  of them into one `TR PEA` (`tr_pea`) account with its positions, cash pocket, balance, and
  imported transactions instead of creating separate `tr_pea`, `tr_pea_2`, and `tr_pea_3` accounts.
  For members already affected by #804, the next sync moves positions and balance onto `TR PEA`
  and zeroes out `TR PEA 2` and `TR PEA 3` to prevent double counting; those empty accounts can
  then be deleted in the UI and will not reappear on reconnect.
- **Enable Banking restricted mode on empty authorized sessions (#752).** When Enable Banking
  returns an `AUTHORIZED` session with zero accounts after the polling window (on completion or on
  retry), Picsou now persists the `ENABLE_BANKING_NO_ACCOUNTS` error code on the requisition, stops
  background retries until the member reconnects, explains the likely restricted-mode cause in Sync
  and the Sync All dialog with a direct Reconnect action, and integrates the code with the
  broken-connector report button. The bank picker, Admin → Integrations → Enable Banking, README,
  and docs now also remind members to link each bank's accounts in the Enable Banking Control Panel
  first when using restricted mode.
- **Opt-in browser bank sidecars in SQLite Docker Compose (#804).** `docker/compose.sqlite.yml` now
  defines the 11 browser-based bank connectors not covered by `APP_NATIVE_SIDECARS=true` (including
  `tr-auth` for Trade Republic, the 7 other Chromium connectors, and the 3 Camoufox connectors)
  behind their opt-in Compose profiles (`tr`, `revolut`, …, `all-connectors`) and forwards
  `APP_SIDECAR_API_KEY` to both `app` and each sidecar, so Trade Republic and other browser
  connectors no longer fail with "sidecar is unreachable" on SQLite Docker deployments. Without a
  profile, `docker/compose.sqlite.yml` still starts only the `app` container.
- **24H chart and holding edits for employee-savings funds.** The 24H net-worth chart no longer
  asks Yahoo for market quotes on Crédit Mutuel Épargne Salariale and Natixis Interépargne funds,
  keeping them flat at the site's valuation instead of returning 404s on fund codes or substituting
  a matching ticker's hourly series. Editing a holding's buy-in on those synced accounts also keeps
  the site's valuation instead of clearing it until the next sync.
- **A bank login approved in the bank's app on the same phone is kept again.** Approving
  Sécur'Pass (Caisse d'Epargne, Banque Populaire) or a CIC / CMES push sends the browser to the
  background, and the phone drops the pending request. Since 1.3.0 the backend then stopped the
  login too, so the session was never stored and the panel kept waiting for an approval already
  given. A login completion now runs to its end whatever happens to the browser's request.
- **Safety-net CTA opens the allocation targets modal.** On Analysis → Pyramid, clicking the
  "Set monthly expenses" button in the Safety net card now opens the "My targets" modal with focus
  on the compulsory monthly expenses input instead of navigating to Settings → Profile, where that
  field does not exist. The surrounding hints across all four locales now also state that monthly
  expenses are configured in "My targets".
- **Enable Banking callback on Picsou Desktop (#590).** Connecting or reconnecting a bank through
  Enable Banking in the desktop app now opens the bank's authorization flow in a dedicated
  "Enable Banking" WebView window instead of navigating the main window away. Any redirect whose
  path ends with `/sync/callback` is intercepted and cancelled before loading, closing the popup
  and forwarding the callback query to the main window so `BankSyncTab` finishes linking in place.
  Closing the window early returns control to Sync cleanly, and the desktop setup wizard now
  proposes the fixed `https://localhost/sync/callback` URL (which does not need to exist). Docker
  and web installs are unchanged.
- **Accounts page header actions wrap on mobile (#800).** The Export data, Add account, Reorder,
  and tab-specific buttons in the Accounts page header now wrap across lines on narrow screens
  (matching the Account detail page header) instead of staying forced onto a single row.
- **Crédit Mutuel Épargne Salariale syncs again.** The site, now "Crédit Mutuel Épargne et
  Retraite Entreprises", moved the saver's space and stopped showing the saver number; every sync
  failed with an upstream format error. Plans now take an id without that number, and an
  account imported before moves to it with its history.
- **Crédit Mutuel Épargne Salariale funds keep the site's valuation.** Like Natixis Interépargne,
  CMES funds are no longer priced from market quotes: a page that values the account, the hourly
  price refresh and the price backfill no longer ask Yahoo for their `CMES-<fund code>` tickers
  (a 404 every time), and a fund with an ISIN shows the site's value instead of a market quote.
- **BPCE insurer contract classification after provider rename (#487).** Caisse d'Epargne and
  Banque Populaire synced PER and assurance-vie contracts are now classified from their stable
  sync provenance (`ce_` / `bp_` external account ID prefix) and exposed via `isInsurerContract`
  on account responses, keeping insurer valuation, history, and euro-fund display intact when the
  user edits the account's provider label.
- **Wise Jars copy warns against double counting with Enable Banking (#761).** The hint under a Wise
  connection on the Banks tab, the Wise Jars connector introduction, and the add-account card no
  longer claim that Enable Banking cannot see Wise Jars; they now explain that jars appear through
  Enable Banking when selected in the Enable Banking Control Panel and warn members to use one
  source or the other, not both.
- **BoursoBank: accounts now get their IBAN** (#772). The sidecar, and the desktop app's built-in
  BoursoBank connector, asked for the RIB page on a path BoursoBank answers with a 404, so no
  current account or livret ever got an IBAN, and nothing said so. It now reads the page BoursoBank
  serves and logs `IBAN_UNAVAILABLE` when an IBAN cannot be read. A BoursoBank account seen for the
  first time through both the sidecar and Enable Banking now lands on one row when the sidecar
  reads its IBAN. When that read fails (`IBAN_UNAVAILABLE` in the sidecar log), the two connections
  keep separate rows, as do two copies created before this fix: delete one of them, and neither
  connection brings it back. If Enable Banking changes an account's ID, its connection can still
  match the surviving row by IBAN.

## [1.3.1] — 2026-11-26

### Added

- **Tracked fund by ISIN in analysis pages (API).** Accounts that hold a single fund without
  individual holding lines (such as a Wise "Stocks" jar synced as a savings account) can now
  declare a `trackedIsin` via the accounts API so the wealth pyramid, projection, and portfolio
  diversification classify and spread the account's balance under that fund instead of cash
  (#685, #760; account form UI follows in a separate pull request).
- **Daily NAV by ISIN for unlisted funds.** Unlisted funds (OPCVM) that carry an ISIN can now be
  priced in EUR from Boursorama's end-of-day NAV when justETF and Yahoo have no quote (#704).
- **CSV import of bank and card statements on every account type** ([#671](https://github.com/Cloeille/picsou-finance/issues/671)).
  The CSV import wizard now opens on a checking account, a card and every other non-investment
  account, manual or synced, except loans. It maps the date, the label and either one signed amount
  or separate debit and credit columns, with an option to flip the sign for card exports that list
  purchases as positive. Lines the account already holds (same date, amount and label) are left out
  and counted, so overlapping monthly statements import once. A manual cash ledger has its balance
  re-anchored on its latest statement; a synced account keeps its provider balance. Investment
  accounts keep the trade import, still on manual accounts only — see
  `docs/features/csv-transaction-import.md`.
- **Direct desktop downloads.** Each release now also publishes the desktop installers under
  version-less names (`Picsou-macOS-arm64.dmg`, `Picsou-Windows-x64.exe`,
  `Picsou-Linux-x64.AppImage`). The README opens with a desktop app section and one download
  button per platform that always serves the latest version.
- **Edit a categorization rule.** Each rule in Budget → Manage has an edit button, and the Automate
  menu of the "To categorize" tab has a "Manage rules" entry that opens the rules (#692).
- **More AI providers.** AI categorization can use Mistral, Google Gemini or any OpenAI-compatible
  server (key optional, and the base URL may end with `/v1`), next to Anthropic, OpenAI, OpenRouter
  and Ollama. The settings form fills the base URL of the chosen provider and suggests the models
  that the provider offers. The stored API key is now sent only to the provider and host it was
  saved for, and a change of provider without a new key clears it.
- **Gulf currencies for accounts.** AED, SAR, QAR, KWD, BHD and OMR can now be picked when
  creating or editing an account. Values convert to EUR like the other currencies (#718).
- **One-click broken bank connector reporting.** Failed sync states for bank sidecar connectors
  and Enable Banking now offer a "Report this problem" action that previews the exact text
  (connector ID, typed error code, app version, and runtime only — no amounts, account names,
  IBANs, usernames, or raw bank error messages) before opening a prefilled GitHub issue in a new
  tab, with nothing sent by Picsou itself.
- **OKX exchange sync.** Connect a read-only API key to track trading and funding
  balances, Simple Earn Flexible, On-chain Earn, and ETH and SOL staking. Choose
  Global, EEA, or US when adding the connection. (#622)
- **Branded iOS and PWA home-screen icon and web app manifest.** Added `apple-touch-icon.png`
  (180×180), 192×192 and 512×512 PNG icons (including a full-bleed maskable icon), and
  `manifest.webmanifest` wired into `index.html`, so saving Picsou to an iOS or Android home
  screen shows the Picsou icon and title instead of a generic placeholder. (#438)

### Changed

- **Shares and ETFs are valued by their ISIN.** A line that carries an ISIN takes its price from
  justETF, then Yahoo on the ISIN's own market, then Boursorama for unlisted funds, before falling
  back to its ticker if none has a quote. A PEA line matched to a US grey-market ticker now gets
  the ISIN's own price instead of the wrong listing, while holdings without an ISIN quote keep
  their existing ticker fallback (still guarded against contradictory quotes on synced bank
  accounts) (#701).
- **Goal cards.** A goal card on the Goals page shows the amount and the progress only. Months
  left, the amount needed per month and the average contribution are in the detail dialog of the
  goal. The dashboard no longer shows a sentence under its goals card.
- **AI setup from the desktop app.** When no AI provider is set up and advanced mode is off, the
  Automate menu of the "To categorize" tab offers to turn advanced mode on and opens the AI
  settings.
- **Faster AI categorization by default.** A new Anthropic, OpenAI or OpenRouter provider starts
  with 8 parallel requests instead of 4. The setting stays, with a hint that says when to lower
  it: each transaction is one request, and a provider that answers with rate-limit errors needs
  fewer of them at once.

### Fixed

- **Natixis Interépargne login failures now log the bank's error codes** (#689).
- **Co-owned loan detail sheet.** The loan summary and amortization schedule
  (`GET /api/accounts/{id}/loan-summary`) now weigh monetary amounts by the viewer's ownership
  share and let co-owners open the sheet instead of answering 404, matching the dashboard
  liabilities card (#548).
- **Natixis Interépargne (desktop app): logins asked to register a passkey now complete.** The
  in-process Rust connector used by the desktop app (and when `APP_NATIVE_SIDECARS=true`) now puts
  off Natixis's passkey registration prompt ("later") and retries the profile check instead of
  failing with an upstream format error (#686, #688).
- **Manual PER and life insurance accounts.** A manual PER or life insurance account now offers the
  buy and sell form, so a fund position can be entered without a detour through a securities
  account.
- **Merchant logos on the account page.** The transactions of an account show merchant logos, as
  the budget pages do (#697).
- **Card labels with a glued Lemonway prefix.** A label such as `CARTE 07/11/26 LMWSNCF CONNECT`
  is now read as `Sncf Connect`, so the merchant is recognised (#691).
- **American Express: log in when AMEX asks for an approval in the AMEX app.** Some accounts confirm
  the login with a push notification instead of a code by SMS or e-mail. The verify page then has no
  channel to pick and the sync failed with "The Amex website format changed". The connector now waits
  for the approval on the phone and completes the login on its own. An approval not given in time
  ends with "The Amex authentication attempt expired". The verify page diagnostic now logs which known
  keywords the page's headings and buttons contain, never their text.
- **BoursoBank: managed PEA holdings under `funds`.** A managed PEA whose trading summary returns an
  empty `positions` list and lists its holdings under `funds` is now imported and reconciled against
  the account valuation instead of failing with `PORTFOLIO_INCOMPLETE` (#398).
- **A bank-valued line is no longer priced from another listing's quote.** On synced BoursoBank,
  Bourse Direct, Fortuneo and the other accounts whose bank values each position, a market quote
  more than twice or less than half the bank's own value for that line is ignored, and the line
  keeps the bank's figure. An ETF resolved to a US grey-market ticker (`MULYF`, 376 EUR for a
  4.41 EUR share) had inflated a PEA by about 30 000 EUR. The holding detail, the Excel export,
  the 24H chart and the range P&L follow the same rule. Snapshots already recorded with the wrong
  value are not rewritten. (#683)
- **BNP Paribas mandatory password change.** When BNP Paribas serves its password-renewal form
  (`form#mcsForm`) on an opaque PingFederate URL after the keypad or second-factor step, the
  connector now detects it from the page DOM and asks the member to update their password on the
  bank's website (`ACTION_REQUIRED`) instead of reporting an unsupported second factor (#727).
- **La Banque Postale sign-in works again.** The bank moved its login to a new page that shows the
  "Pour plus de sécurité" step without changing the address, so the connector never pressed
  *Continuer*: no notification reached the phone, and the connection failed after the keypad as
  "temporarily unavailable". The connector now continues that step and waits for the approval on
  the phone, and a refused password is reported as such. A login that asks for an SMS code or
  Certicode Plus still fails, with the screen named in the sidecar log.
- **Natixis Interépargne: logins asked to register a passkey now complete.** After the password
  and the code, Natixis can ask for a passkey to be registered. Picsou now puts it off, as the
  "later" button of the saver space does, instead of reporting a website format change. (#686, #688)
- **Reject oversized crypto exchange quantities.** Sync reports an invalid exchange response
  when a position or asset total exceeds the supported range and keeps the previous balance. (#755)
- **Enable Banking: the scope note no longer sends savings accounts elsewhere.** The Banks tab and
  the first step of the Enable Banking setup said only current accounts are synced, and pointed to
  other integrations for savings accounts. They now say savings accounts come through too when the
  bank shares them; only PEA and life insurance need another integration.
- **Enable Banking: savings accounts are imported as savings.** An account the bank declares as
  savings (a passbook, a Wise jar) was imported as a current account, so it stayed out of the
  safety net of the wealth pyramid. It is now a savings account. Accounts already imported this
  way are fixed on the next sync; a type other than current account, chosen by hand, is kept.

## [1.3.0] — 2026-11-24

### Added

- **Native Rust backend (`backend-rs/`).** Rewrote the Picsou backend in Rust with full API, MCP,
  OAuth, and Flyway migration parity, bringing significantly lower memory usage and faster startup
  times while keeping the existing PostgreSQL schema and frontend contract intact.
- **Embedded SQLite dual-engine support.** Picsou Desktop now runs exclusively on an embedded SQLite
  database (removing the bundled PostgreSQL server and `pgtools` runtime), and self-hosters can now
  deploy a single-container SQLite stack with `docker/compose.sqlite.yml`. PostgreSQL 16 remains
  fully supported for multi-container Docker and Kubernetes deployments.
- **Desktop Grand Public experience.** Streamlined Picsou Desktop for local personal use with
  1-step local onboarding, loopback-only hardened auto-login (single-use launch token, strict `Host`
  allowlist, and cross-site request checks), optional Desktop password lock coordinated with
  two-factor authentication (password lock required before enabling 2FA, and 2FA must be disabled
  before turning off the lock), clear browser guidance when authorizing external OAuth/MCP clients
  while unlocked, external links that open in the system browser, a tray menu and startup screen
  in the system language (English, French, Spanish, German), launch at login as an opt-in choice
  in the tray menu, and an opt-in **Advanced Mode** toggle in Settings for admin, API/MCP, and
  developer controls.
- **Native OS WebView bank connectors for Picsou Desktop.** BNP Paribas / Hello bank!, American
  Express, and Revolut now authenticate directly through a sandboxed native OS WebView window in
  Picsou Desktop, eliminating the need for local Chromium or Camoufox containers.
- **Six pure-HTTP bank connectors compiled natively into Rust.** BoursoBank (`bourso-auth`), CIC
  (`cic-auth`), Crédit Mutuel Épargne Salariale (`cmes-auth`), DEGIRO (`degiro-auth`), Natixis
  Interépargne (`natixis-auth`), and Sofidy (`sofidy-auth`) can now run in-process inside the Rust
  backend via `APP_NATIVE_SIDECARS=true` (or `nativeSidecars: true` in the Helm chart, `false` by
  default in this release; explicit `<BANK>_AUTH_URL` overrides still take precedence).
- **Native `picsou healthcheck` CLI and Docker `HEALTHCHECK`.** Added a built-in `picsou healthcheck`
  subcommand wired into the Docker image `HEALTHCHECK` so container health probes work out of the
  box without `curl` or `wget`.
- **Demo frontend image published by CI.** `ghcr.io/<owner>/picsou-finance/demo` (nginx, port 8080, `VITE_DEMO_MODE=true`, built from `docker/Dockerfile.demo`) follows the same tags as the app image, so a public demo site can track `nightly` instead of a hand-built image.

### Deprecated

- **Python HTTP bank sidecars (`bourso-auth`, `cic-auth`, `cmes-auth`, `degiro-auth`,
  `natixis-auth`, `sofidy-auth`).** Deprecated in favor of the in-process Rust connectors enabled
  with `APP_NATIVE_SIDECARS=true` (or Helm `nativeSidecars: true`). They remain deployed by default
  in Docker Compose and Helm during the transition period.

### Removed

- **The Java backend.** The Rust backend is the only one: the Java sources, their Maven build and
  their tests are gone, and the PostgreSQL migrations now live in `backend-rs/migrations/` (same
  files, same Flyway history). Nothing changes for an existing database. The backend reads
  environment variables only: `SPRING_APPLICATION_JSON`, `-D` properties and `--spring.*`
  arguments, which the Java backend accepted, are ignored. So are the alternative names Spring
  derived from a property (`APP_SECURE_COOKIES` for `SECURE_COOKIES`, for instance): set the
  documented name. The experimental Powens adapter,
  which existed only in Java and was never enabled, is gone with it.

### Fixed

- **Enable Banking: bank cards are imported as cards.** A card the bank declares as such (Boursorama's
  immediate- and deferred-debit cards, for instance) was imported as a current account named
  `immediat_debit` or `delayed_debit`. It is now a card, immediate or deferred debit, named after the label
  the bank shows (e.g. the card brand and holder), and its balance counts as a debt. Accounts
  already imported this way are fixed on the next sync; a type other than current account, or a
  name you typed, is kept. When a card's balance cannot be read as an amount owed (positive, or
  only the credit left), the card still syncs with its transactions and its balance is left as it was.
  Two gaps remain: immediate-debit purchases are still counted twice in the budget, and a
  deferred-debit card has no due date yet (#667, #668). (#664)
- **Words in buttons and fields are spaced like the rest of the page.** The wider word spacing
  of the theme never reached button labels, tabs and fields, whose words sat half as far apart
  as the text around them ("Ajouter un compte" read almost as two words).
- **No more font error in the browser console.** A small part of the font was embedded in the
  stylesheet, which the Content-Security-Policy refuses; the browser logged an error on every page.
- **A one-time code is accepted once.** A two-factor code, a recovery code or an OAuth
  authorization code sent twice at the same instant could be accepted by both requests.
- **A co-owner can open the wealth pyramid and the diversification, and export a shared account
  to Excel.** All three failed for a member who co-owns an account without owning it: the two
  analysis pages answered "account not found" as soon as the shared account held securities or
  crypto, and the export ended in an error. The analysis counts the shared holdings at the
  member's share; the workbook shows the whole account with the ownership share beside it.
- **A second Finary import no longer fails on history older than 2000.** Rebuilding the balance
  history only read back the snapshots from 2000 on, so importing a file with an older transaction
  a second time failed, and a balance typed by hand before 2000 was ignored.
- **A Solana wallet holding one token in several accounts shows the whole amount.** A wallet can
  keep a token (USDC, for instance) in more than one token account; only the last one was kept as
  the holding, so the wallet was undervalued.
- **A CORUM or Sofidy sync interrupted by a restart no longer stays "in progress".** It could not
  be started again until the bank was disconnected and reconnected. It is now marked as failed at
  startup, like the other banks, and can be retried.
- **The Excel export accepts an account name ending with an apostrophe and dates before 1900.** A
  sheet name left with a leading or trailing apostrophe made the export fail, and a date before
  1900 (an old purchase date) came out as an unreadable cell; it is now written as text.
- **A custom classification is found again when its ticker was typed with spaces around it.** The
  ticker was stored without them but looked up as typed, so the classification could not be read
  back or changed.
- **The Enable Banking call log records calls again.** The admin page's "Diagnostic API Enable
  Banking" panel stayed empty because the connector no longer wrote to it. Every response from
  Enable Banking is recorded again, in memory only and bounded (200 newest calls, 256 K
  characters per body, 8 M in all). The panel and the `.txt` export now warn that they hold raw
  bank data to review before sharing. (#665)

## [1.2.2] — 2026-11-21

### Added

- **Account list display order and collapse (Tout tab).** A "Réorganiser" mode on
  `/accounts` > Tout adds per-card up/down arrows and a collapse eye, persisted per
  viewer — owned or shared (`PUT /api/accounts/display-order`, `PUT /api/accounts/{id}/display`, `V152`).
  Order applies within each section (wallet groups, then standalone accounts); collapsing
  hides the card behind a recap row with its total.
  Unlike `hidden`, collapsed accounts stay in every total, budget and chart — see
  `docs/features/account-list-display.md`.
- **Banque Populaire: import personal and home loans (6/12, 6/13).** Both loan kinds are now imported with
  their borrowed amount, rate, installment and dates, as on Caisse d'Epargne. The two bank apps' sign-in
  settings come from the bank's public web app configuration and are not yet verified against a real account:
  if a loan app refuses them, the loan is still imported from its balance with no details and the session
  stays connected. Sync logs name the field that could not be read (never a value) so a report can be
  precise. (#567)
- **Transfers between your own accounts are recognised.** After each sync, a debit on one of your
  accounts and the matching credit on another (same amount and currency, at most three days apart)
  are both categorised *Virement interne*, so cash flow and the flow diagram stop counting them as
  spending and income. A category you chose by hand is never changed, and when two legs could
  match, Picsou leaves them alone rather than guess. See `docs/features/budget.md`. Closes #450.
- **Louve Invest SCPI sync (verified against one real account).** Connect Louve Invest from the
  Sync page or Add Account: Picsou sends you to Louve's own consent page and asks only for
  read-only access to your portfolio (`portfolio:read`); no Louve password is typed into or stored
  by Picsou, and no connector container is needed. The SCPI shares you hold in full ownership are
  synced daily into one SCPI account per fund, valued at the withdrawal price, with the
  subscription price, management company, ISIN and declared distribution filled in. An existing
  account named "Aurore" or "Louve Invest - Aurore" is linked rather than duplicated. Shares held in
  bare ownership or usufruct are listed but not valued, and life-insurance contracts are not
  synced yet. Louve sends you back to the Picsou address you connected from, which must be one
  of the allowed origins in Administration > Security (HTTPS, or `localhost` for development).
  The encrypted OAuth tokens are stored by `V153`; the instance's Louve client registration is
  kept in the application settings. See `docs/features/louve-invest.md`.

### Changed

- **Goal cards no longer show an "On track" / "Behind" tag.** The cards and the goal detail keep
  the figures behind that verdict (required monthly pace, average contribution, months left), so the
  comparison stays readable without a coloured tag competing with the page's actions.
- **Calmer peer loan page.** The summary card is titled "Loan summary" (the borrower is already
  the page title) with the loan period in your language; the forecast card is hidden on a closed
  loan that has nothing to forecast; the write-off note added when closing a loan is translated;
  each repayment reads on two lines with Edit and Delete buttons. Dismiss buttons on alerts and a
  few other text-only buttons now use the same icon buttons as the rest of the app.
- **Trade Republic: native crypto gets its own `TR Crypto` account.** Coins bought on Trade Republic
  (Bitcoin and the like) moved out of `TR Titres` into a new `TR Crypto` account, so they show under
  Accounts > Crypto with live CoinGecko prices and coin logos. Crypto ETFs and ETCs stay in `TR Titres`.
  On the first sync after the upgrade, `TR Titres` drops by the crypto amount and `TR Crypto` takes
  it, so net worth does not move; past transactions and snapshots stay on `TR Titres`, and CSV imports
  do not duplicate earlier crypto trades. `TR Crypto` is a new account: sharing with another member,
  exclusions and goal links set on `TR Titres` are not copied to it, set them again if you use them.
- **A missed daily sync is made up once.** When Picsou was off or the machine asleep at 08:00, the bank
  sync and the balance snapshot now run within a minute or two of the next start or wake, once, not
  once per missed day. The weekly and monthly jobs follow the same rule. The first start after the
  upgrade only records the time and waits for the next slot. See
  [Scheduler catch-up](docs/features/scheduler-catch-up.md). (#585, part of #235)
- **Caisse d'Epargne and Banque Populaire: the Sync tab names the contracts it does not import and counts them.** A personal loan (`6/12`), a home loan (`6/13`) and a revolving credit (`2/11`) show their name next to the code, and the success line adds how many contracts were not imported, so a missing loan is no longer silent. The revolving credit is never imported; a loan lands in this list only when Picsou cannot read its entry. Contracts of any other family keep the bare code. (#567, #486)
- **Savings configuration banner and direct tab link.** Replaced the legacy emerald banner on `/accounts` with a neutral card matching the 1.2.1 design system, and clicking "Configurer" now opens the account detail page directly on the **Configuration livret** tab (`?tab=config`).
- **BNP Paribas Clé Digitale approval guidance and live verification docs.** Updated the waiting and timeout messages for BNP Paribas mobile approvals across all four locales to remind users to check the paired Clé Digitale device and pending approvals inside the mobile app, and documented the live-verified Docker Camoufox Clé Digitale flow in `docs/features/bnp-paribas.md`.
- **Budget recurring payments redesign.** Rebuilt `/budget/subscriptions` (`RecurringTab`, `SubscriptionCard`, `ActivityFeed`) to match the 1.2.1 visual language: added a compact top-aligned 3-card KPI strip (monthly recurring expenses, monthly recurring income, upcoming 30-day total), moved **Detect** and **Add** actions into the primary recurring list header, removed purple/AI sparkle icons and rainbow avatars in favor of monochrome directional tiles, stripped raw SEPA/bank mandate noise from recurring labels, and refined all four locales into natural, concise phrasing.
- **Compact budget envelopes and cleaner card actions.** Removed double vertical padding on Budget envelope cards and Goals cards, switched envelopes to a compact 2-column grid with click-to-edit (moving Delete cleanly inside the edit dialog), moved Goal card actions (Calendar, Edit, Delete) into `GoalDetailModal`, and collapsed Recurring plan card actions into a single overflow menu.
- **Recurring payment badges and price-change spacing.** Replaced the amber `DUE_SOON` badge with a neutral secondary gray badge matching the rest of the interface, and normalized word spacing on the price-change indicator in `SubscriptionCard`.
- **Sidebar What's New GitHub link.** Removed the leading star icon to reduce visual clutter and darkened the right-hand external link icon (`text-foreground`) for clearer contrast.
- **Custom return rate simulator in wealth projection.** Added an optional annual percentage input (e.g. `12%`) in Analysis > Projection (`ProjectionSection`) that plots a live custom curve using the same geometric monthly compounding as the backend and displays the projected final amount and gains for the selected horizon.
- **Cleaner net-worth performance and debt breakdown spacing.** Removed the redundant visible "performance portefeuille" suffix on Dashboard, Accounts, and Account Detail summary cards (preserved as `aria-label` for accessibility) and tightened the net-worth assets-minus-liabilities breakdown row on Dashboard so each label stays grouped with its amount.
- **Unified progress bar sizing and shape.** Standardized `<Progress>` and all custom progress/distribution bars across Dashboard, Goals, Budget, Analysis, Family, Loans, Liabilities, and Setup sub-steps to a single `h-2 w-full rounded-full bg-muted` pill style, backed by a CI guardrail in `design-guardrails.test.ts`.
- **Site-wide icon harmonization (macOS restraint).** Removed decorative icons from all horizontal tab bars (Budget, Settings, Admin, Goals calendar), all `CardTitle` / `DialogTitle` / section headings across Settings, Admin, Budget, Family, Property, OAuth, and What's New, KPI card labels in Budget, and Enable Banking / Crypto setup step headers. Documented the icon charter in `DESIGN.md` and enforced it in `design-guardrails.test.ts`.
- **Migrated icon library to Phosphor Icons (`@phosphor-icons/react`).** Replaced `lucide-react` across the entire frontend with `@phosphor-icons/react` (`weight="regular"` globally via `IconContext.Provider`, `weight="fill"` on active sidebar and mobile navigation items), updated `vite.config.ts`, `components.json`, `DESIGN.md`, and enforced the single-library rule in `design-guardrails.test.ts`. Icons stay hidden from screen readers by default, as with lucide (`lib/icon-defaults.ts`).
- **Redesigned sidebar What's New card.** Simplified `SidebarWhatsNewCard` into a single neutral gray card (`bg-muted/50`) with a squared `rounded-md` version tag, diagonal `ArrowUpRight` indicator, and clean title/summary hierarchy, removing the bolted-on GitHub star footer row from the sidebar (kept inside the What's New dialog and Settings > About).
- **Eliminated double vertical padding on Card banners and cards site-wide.** Removed redundant `py-*` / `p-*` vertical padding on 86 `<CardContent>` instances across 27 files (Budget overview nudge banner, AccountCard, PocketCard, SavingsRateCard, GoalCalendarPage, and all Sync status/login cards) since `<Card>` already provides symmetric `py-4` / `py-3`, and upgraded `design-guardrails.test.ts` to block future regressions.
- **Removed static point markers on all chart curves site-wide.** Removed the `24H` / `7D` dot markers in `NetWorthChart` and explicitly enforced `dot={false}` on every Recharts `<Area>` and `<Line>` curve (`PropertyValuationChart`, `BalanceHistoryChart`, etc.), backed by `DESIGN.md` and a CI guardrail in `design-guardrails.test.ts`.

### Fixed

- **Profile photo upload now works under the production CSP.** `resizeProfilePhoto` read uploaded images via a `blob:` URL (`URL.createObjectURL`), which Spring Boot's production `Content-Security-Policy` (`img-src 'self' data: https:`) blocked — causing valid PNG, JPEG and WebP files to fail with an "invalid image" error. It now reads files through `FileReader.readAsDataURL` so uploads comply with the strict CSP without weakening it.
- **Account reorder controls no longer overlap account type badges.** In `/accounts` reorder mode ("Réorganiser"), the move-up, move-down and collapse buttons floated over the top-right corner of each card and collided with badges like "Compte titres" or "Compte courant". They now sit inside an in-flow hairline `CardFooter` bar at the bottom of `AccountCard`, keeping titles, badges and card heights cleanly aligned across the grid.
- **Trade Republic bonds are valued correctly again.** Bonds listed under Trade Republic's
  `bonds` category were not detected as bonds, and the nominal currency was not read, so their price
  could be off by a factor of 100 or left empty. A Polish IKE wrapper now syncs as a brokerage account
  (`TR IKE`), for accounts created from now on.
- **BoursoBank syncs a PER.** A PER on the dashboard was read as a securities account, its
  trading-board lookup answered 404, and the whole sync failed with `UPSTREAM_FORMAT_CHANGED`,
  so no account was imported. The PER is now read from its own page: one position per fund,
  merged across compartments, and a payment not yet invested as cash. If that page cannot be
  read, the PER keeps its last values and the other accounts still sync; for now only the
  sidecar log says so. (#351, #624)
- **BoursoBank: a notice shown instead of the dashboard no longer breaks the sync.** When the bank
  parks the dashboard behind a notice it lets you postpone (a card renewal offer, for instance),
  the connector now follows its "Voir plus tard" link and reads the accounts. A notice that cannot
  be postponed is reported by name instead of `Dashboard carried no account section`.
- **Deleting a property no longer breaks the loan linked to it.** A loan or peer loan still linked
  to a deleted account could not be read, and the accounts page failed with an error. Deleting an
  account now unlinks them, and the upgrade repairs the loans already in that state (`V154`).
- **American Express login no longer stalls behind the cookie banner.** When the consent banner
  showed up after the login form, it blocked the sign-in click and the connection failed with
  "Impossible de joindre American Express". It is now declined whenever it appears (#568).
- **BoursoBank syncs a PEA-PME holding unlisted instruments.** Crowdfunding lines
  (Homunity) have an ISIN but no ticker, and one such line failed the whole sync
  with `UPSTREAM_FORMAT_CHANGED`, so no account was imported. The line now syncs
  under its ISIN; a line with neither ticker nor valid ISIN is still refused.
- **An account or transaction name containing `$t(` no longer freezes the page.** i18next before
  26.4.4 backtracked exponentially on such a value inside a translated sentence: a name of about
  35 characters blocked the browser tab for minutes. i18next is now 26.7.2.
- **Bank search explains when Enable Banking is not set up.** Instead of a misleading "showing France
  only" error, bank search now says Enable Banking is not configured: an admin gets a link to
  Administration, a member is asked to contact the administrator. The country-list error no longer
  wraps inside the narrow country selector.

## [1.2.1] — 2026-11-20

### Added

- **Sidebar "What's new" card and release changelog dialog.** A compact card above the sidebar account menu previews the latest release highlights, tracks whether the current version has been read, opens a localized changelog modal, and links directly to starring Picsou on GitHub.
- **Live version and update check in Settings (Space & system).** The About section now displays the running backend release version, shows whether an update is available, provides one-click update verification and copyable Docker Compose upgrade commands for admins, and opens the What's new dialog.
- **Custom profile photo upload.** Users can click their avatar in Settings (Profile & account) to upload a locally resized profile photo shown across the sidebar account switcher and settings.
- **Automated UI design guardrails in CI (`design-guardrails.test.ts`) and contributor design standards.** `CONTRIBUTING.md`, `DESIGN.md`, and the pull request template now document the exact typography, layout widths, tab bars, modal safeguards, empty states, icon/disclosure rules, and copy rules, enforced automatically during `make test-frontend`.

### Changed

- **Unified typography and readable body copy.** Standardized the entire interface on Plus Jakarta Sans (`@fontsource-variable/plus-jakarta-sans`), upgraded dense `text-xs` body/helper paragraphs to `text-sm`, softened input placeholders, and replaced telegraphic French labels and all "IA" abbreviations with full, natural French ("intelligence artificielle").
- **Redesigned sidebar and privacy mode.** Consolidated the sidebar footer into a single account menu (Settings, Sync, Hide/show amounts, Administration, Logout) and fixed privacy mode (`hideAmounts`) leaks in Budget overview and Holding details.
- **Dynamic Accounts category bar and detail-page account actions.** The Accounts filter bar now displays only populated categories (up to 5 plus "All") and tucks empty or overflow categories into a custom "More" dropdown; edit and delete controls moved from card hover overlays into the Account detail page header.
- **Redesigned Budget (Categorize & Manage), Settings (Appearance & Space), Admin AI provider, and Dashboard widgets.** Simplified Budget > Categorize with a single "Automate" menu and readable transaction labels; rebuilt Budget > Manage into three full-width cards with an instant cycle-start-day selector; replaced the permanently open Admin AI form with a collapsible provider summary card; added a title and balanced layout to the Dashboard distribution donut; standardized time-range selectors (`24H`, `7J`, `1M`, `3M`, `YTD`, `1A`, `Tout`) with full tooltips; harmonized all tab bars and framed empty states site-wide; replaced all OS-native `<select>` and `<details>` elements with custom Radix/Lucide components; replaced hardcoded French tax brackets with a country-neutral marginal tax rate input.

### Fixed

- **Modal vertical and horizontal overflow across all 42 dialogs.** Constrained `DialogContent` to `max-h-[calc(100dvh-2rem)]` with internal vertical scrolling and `grid-cols-1 *:min-w-0 overflow-x-hidden`, fixing tall forms and preventing long unbroken strings (such as IBANs in the rule-creation modal) from clipping dates, amounts, or action buttons off-screen.
- **Strict popover/modal z-index hierarchy and viewport collision padding.** Ensured dropdowns, selects, tooltips, and dialogs never overlap in the wrong order or clip against screen edges.
- **Goals recurring allocation picker.** Replaced misleading numeric placeholders, added an equal-split helper, and prevented checked allocations with missing amounts from being silently dropped on save.
- **Account editing bank picker layout and spurious country load error.** Kept the manual account provider field clean and full-width when Enable Banking is not configured, and constrained `BankCountrySelect` width so errors never overlap adjacent form fields.
- **La Banque Postale accounts show the bank's logo.** The connector writes `La Banque Postale` as the account provider but the frontend had no bundled mark for it, so the accounts fell back to the color circle. The official mark now ships with the app.
- **La Banque Postale login survives the bank's CloudFront rotations.** The sidecar pinned two distributions, so every rotation broke the keypad scripts and the login failed. It now auto-admits a shape-valid distribution the page requests for the first time — main-frame scripts and data beacons, anti-fraud subframes, never a top-level navigation — scoped to the login attempt, capped, loudly logged (host, path, resource type, frame), plus an operator-provided `LBP_EXTRA_CDN_HOSTS` list for emergencies. Websockets and the httpx replay path still refuse anything off the bank origin.
- **"Financial assets" on the dashboard counted money lent to people.** In that mode the figure and the curve included a peer loan, while the donut beside them did not, so the two disagreed (a 1,000 livret, a 5,000 PEA and 2,000 lent showed 8,000 next to a donut adding up to 6,000). A peer loan now counts in net and gross wealth only, as the [peer loans decision](docs/decisions/2026-11-05-peer-loans-receivable.md) describes: a real asset, but not an investment.

## [1.2.0] — 2026-11-12

### Added

- **BNP Paribas and Hello bank! sync (partly verified against one real account).** A new `bnp-auth` sidecar
  (Camoufox) signs in on the bank's own page: you type the customer number, click the six digits of your
  password on the bank's shuffled keypad in Picsou (only positions are sent, the password is never stored),
  then confirm with the Cle Digitale app or an SMS code when the bank asks for one. Picsou imports current accounts, savings,
  securities accounts with positions, life insurance (balance only), PER and loans, and lists products it
  does not recognise without guessing. Only the encrypted session cookies are kept (`V150`). One
  owner-assisted run covered the login, current and savings accounts and their operations on BNP Paribas;
  the second factor, Hello bank!, securities, life insurance and loans are unverified, see
  `docs/features/bnp-paribas.md`. Closes the connector part of #306.
- **Banque Populaire: import Plan Épargne Retraite (PER).** A PER (family 4, sub 05)
  is synced via the Natixis Assurances portal with its funds and euro fund, matching
  Caisse d'Epargne support. (#524)

- **Banque Populaire: remember identifier across reconnections.** The customer
  identifier from the last successful login is stored encrypted at rest on its `sidecar_session` row (`V148`),
  and reconnecting offers to reuse it along with its associated regional bank,
  matching the Caisse d'Epargne reconnection flow. The user can choose to type
  another identifier instead. Passwords and virtual keypad inputs are never stored.

- **SimpleFIN accounts show their bank and their positions.** A Chase and a Fidelity account now read "Fidelity Investments · via SimpleFIN"
  instead of "SimpleFIN", and show the bank's logo when logos are enabled in the budget settings. A new account for which the
  bridge reports positions is created as the new **Brokerage account** type (any broker, any country or tax wrapper: Roth IRA, HSA,
  401(k), taxable) and lists its individual positions, each valued at the bridge's figure when the price feed cannot find it. A buy-in
  the bridge reports as 0.00 is treated as unknown (one you entered yourself is kept), and money-market sweep funds count as cash.
  A portfolio the bridge returns in part is left as it was rather than replaced. Accounts already synced get their bank on the next
  sync; one typed Checking keeps that type, so change it to Brokerage once to import its positions.

### Fixed

- **`:latest` could go back to an older schema.** Every push to `main` also tagged `:latest`, so
  when a merge was reverted on `main`, installs that auto-update `:latest` were handed an image
  with fewer migrations than their database had already run, and the app crash-looped (#553).
  `:latest` now moves only to the highest stable version tag. `main` keeps `:nightly` and
  `:sha-<short>`.
- **An older image on a newer database died in Hibernate instead of at Flyway.** Spring Boot
  defaults Flyway to ignore applied versions the image does not ship, so after V131–V146 had been
  applied, an image that only ships up to V128 logged `Schema is up to date` and then failed with
  `Schema-validation: missing table [amex_session]`
  ([#553](https://github.com/Cloeille/picsou-finance/issues/553)). The app now refuses to start
  with Flyway's `Detected applied migration not resolved locally` error naming the missing version,
  as the release migration CLI already did.
- **Trade Republic sync wrote account data to the backend log.** Each sync logged the raw answers of
  Trade Republic at INFO: the cash account number, the balance, every position's quantity and buy-in
  price, and the account value. The log now keeps the id, type and size of each answer and the number
  of positions. Raw answers are logged only when you set
  `logging.level.com.picsou.adapter.TradeRepublicAdapter=TRACE`.
- **A mortgage split could only be edited through the API.** The ownership editor lived on the
  property sheet alone, so a loan kept whatever split it already had — no rows by default, the
  administrative owner holding 100% — while the property showed its own split. The loan account
  sheet now carries the same editor, so each mortgage gets the split the backend already accepted.
  The editor sits next to the loan section rather than inside it, so the split stays editable
  even when the loan has no debt details or the viewer is a co-owner (issue #550).
- **Revolut sync failed with "Failed to sync Revolut accounts" when a card payment settled days
  after it was made.** Revolut lists transactions by creation date, and the connector moved through
  the pages by settlement date. With a late settlement the pages overlapped, the read stopped, and
  the whole sync was refused, balances included. The connector now follows the creation date.
- **Family dashboard and MCP history counted Revolut pockets twice.** A Revolut wallet's balance
  is the sum of its pockets, which is why the dashboard leaves pockets out of net worth. The
  family dashboard's shared net worth added each pocket on top of its wallet, and the MCP
  `get_net_worth_history` and `get_profit_and_loss` tools did the same when called without
  account ids. A pocket now counts only when its wallet is not in the same list.
- **Long descriptions overflowed the rows of the "Add account" source list.** A description longer than the dialog (Caisse d'Epargne, German or Spanish copy, any row on a phone) kept its one-line width, ran past the card's right edge and pushed that row's arrow out of line with the others. A description now wraps inside its row, clamped to two lines with the full text as a tooltip, and every arrow keeps its size and position.
- **The dashboard holdings card counted property, SCPI and Revolut pockets as cash.** Its
  "Euros" line added up every account that is neither a holdings account nor a debt, so a flat
  or an SCPI was shown as euros, and a Revolut wallet's money was counted again through each of
  its pockets. The line now adds up bank and savings accounts only, the same types as the Cash
  tab, and leaves out a pocket whose wallet is in that same list.
- **Savings interest projection counted early-year movements twice.** When the first balance
  snapshot of the year came after some of that year's deposits or withdrawals (a livret connected
  mid-year, or a snapshot rebuilt from the ledger), those movements were already in the opening
  capital and were added again quinzaine by quinzaine. The opening capital is now the snapshot
  minus the movements booked up to its date.
- **HTTPS access by LAN IP.** The bundled Caddy proxy now uses `PICSOU_DOMAIN` as its default TLS SNI when a client omits SNI, allowing it to select the certificate for the configured site address.
- **The dashboard showed the whole loan instalment to every co-owner.** `monthlyPayment` (and so
  `totalMonthlyPayment`) was the full loan's instalment while the balance was weighed by the
  member's share, so on a 50/50 loan each co-owner saw half the remaining capital but the full
  monthly payment. The instalment is now weighed by the same share as the balance, on the
  dashboard and in the real-estate summary; `percentPaid` stays the loan's own progress.
- **Fortuneo sync failed on accounts with a long history.** The sidecar answered `/accounts` fine, but the backend rejected any payload over Spring's 256 KB default buffer (`DataBufferLimitException`, surfaced as `UPSTREAM_UNAVAILABLE`). The Fortuneo adapter now allows 16 MB like the Caisse d'Épargne one.
- **Other bank sidecars could fail the same way on a long history.** Amex, Amundi, Bourse Direct,
  BoursoBank, CIC, Crédit Mutuel Épargne Salariale, CORUM, DEGIRO, Revolut, Sofidy and Trade
  Republic still decoded their sidecar's answer with Spring's 256 KB default. The 16 MB limit now
  lives in `SidecarWebClientFactory`, so every sidecar adapter gets it.

### Changed

- **Peer loans: the transaction sheet points at the loan.** A transaction that is a
  lending outflow or a linked repayment now carries its loan, and its detail sheet hides
  the "Create a loan" / "Assign to a repayment" actions (they could only fail as
  "already linked") in favour of a link to the loan. The repayment dialog shows the
  remaining due next to the accrued interest, and deleting a repayment asks for
  confirmation first, saying what happens to its cash movement: it is deleted with the
  row when Picsou wrote it, it stays in its account when the repayment only links an
  existing transaction, and it is not mentioned when the row has none. See
  [Peer loans](docs/features/peer-loans.md).

- **The app image is one non-root Java process.** nginx, supervisord and the shell entrypoint are
  gone. The container runs as uid 1000 on port 8080; Compose and Helm hand `/data` to that user
  (`data-permissions` service, `fsGroup`). Tomcat trusts forwarded headers only from
  `PICSOU_PROXY_IP` for the client address, and no longer trusts loopback; the public scheme,
  host and port are applied from any peer as nginx did, so an undeclared HTTPS proxy keeps
  working. Helm probes use `/actuator/health/liveness`. An explicit
  `SERVER_TOMCAT_REMOTEIP_INTERNAL_PROXIES` takes precedence over `PICSOU_PROXY_IP`, and the
  datasource password follows Spring's usual order (`--spring.datasource.password`, `-D`,
  `SPRING_DATASOURCE_PASSWORD`, then `POSTGRES_PASSWORD`).
  **Upgrade:** `data-permissions` runs `chown -R 1000:1000 /data` before each app start
  (`deploy.sh` runs it too). A bind mount where `chown` is ignored (SMB/CIFS) needs the mount
  options `uid=1000,gid=1000`. Without Compose (plain `docker run`), or with
  `docker compose up app --no-deps`, run once before the first start of the new image:
  `docker run --rm --user 0 --entrypoint chown -v <your-data-volume>:/data
  ghcr.io/cloeille/picsou-finance:<tag> -R 1000:1000 /data`; until then the app refuses to start
  (`Cannot write secret file … AccessDeniedException`) and generates nothing. The app's
  `depends_on` now uses the long form; an override file in the short form still merges.
  Behaviour changes: authenticated uploads follow Spring's 10 MB multipart limit instead of
  nginx's 1 MB body limit, while the anonymous endpoints (`/api/setup`, `/api/auth/`,
  `/oauth2/register`) keep a 1 MB cap (`AnonymousBodyLimitFilter`, HTTP 413). Form-encoded
  PUT/PATCH/DELETE bodies are no longer parsed; no endpoint used them (multipart uploads are
  unchanged). No proxy timeout cuts slow requests and no proxy buffers slow clients any more, so
  put Picsou behind your own proxy when it faces the internet. A stopped backend is a refused
  connection instead of an nginx 502.
  The unused `./secrets/enablebanking.pem` mount is gone: the app never read it, the wizard keeps
  the key in `/data/keys`. If you pointed `ENABLEBANKING_PRIVATE_KEY_PATH` at
  `/run/secrets/enablebanking.pem` yourself, remove it from `docker/.env` and recreate the app
  before you import the key in Admin → Integrations (the import writes to the configured path
  while it is set; unset, the key is stored in `/data/keys`). Or keep managing the file yourself
  and add the mount back in a Compose override file. Helm mounts
  `app.enableBanking.existingSecret` as `0440` and refuses to render it without
  `app.podSecurityContext.fsGroup`, the group that lets uid 1000 read it.

### Added

- **La Banque Postale replacement connector.** A dedicated sidecar reads the current
  account and the savings products Enable Banking cannot reach (Livret A, LDDS, LEP,
  Compte sur Livret, Livret Jeune), then replaces the Enable Banking connection for
  this bank. The login runs in headless Chromium (shuffled keypad clicked by the user,
  mobile approval), the identifier can be remembered encrypted, and the regulated
  livrets get their default savings configuration on import. The connector is wired
  into the Sync tab, Add-account and the dashboard Sync all modal. Migrations V129-V130.
  Validated live on an isolated stack by the author (current account, Livret A and
  LEP, 27 transactions); the maintainer live run is still pending. See
  [La Banque Postale](docs/features/la-banque-postale.md).

- **Banque Populaire sync.** A new Sync tab connects a Banque Populaire account: pick your
  regional bank, type your identifier, click your digits on the bank's keypad and approve in
  Sécur'Pass. Imports the current account, Livret A, Livret Jeune, LDDS, Compte sur Livret and PEL
  with their transactions, and term deposits and cooperative shares with their synthesis
  balance, on demand. It shares the Caisse d'Epargne code through the BPCE platform; cards,
  loans and revolving credit are not imported. The PER is read from the Natixis Assurances portal.
  The accounts carry your regional bank's name
  (for example "Banque Populaire Rives de Paris") and, when Enable Banking is configured, its logo.
  Enable the `banque-populaire` Compose profile. The shared code also fixes Caisse d'Epargne: a
  Livret Jeune (same BPCE product code as the Livret A) is now imported as a Livret Jeune, and a
  LEP-labelled one as a LEP; an account imported under the wrong type is re-typed on its next
  import and keeps its history.
  See [Banque Populaire sync](docs/features/banque-populaire.md).
- **Caisse d'Epargne: PEL and LEP.** A Plan d'Epargne Logement and a Livret d'Epargne
  Populaire are now imported with their balance and transactions, like the Livret A.
  Contracts Picsou still does not import are listed in the Sync tab as `family/sub` (e.g. `4/02`)
  instead of the family alone, and the sidecar logs one line per such contract with its codes
  and the length shape of its id (plus the id's letters and the bank's catalogue product name
  when `CE_LOG_PRODUCT_DETAILS=1`), so the next product can be identified from a real sync.
  No contract number, account name or balance is shown or logged.
  **Upgrade:** update the `caisse-epargne-auth` sidecar and the app together (the sidecar image
  is `:latest` in Compose); an older app refuses the whole sync, current account included, as
  soon as you hold a PEL (a LEP alone is already known to it). If you created a PEL or LEP by hand, delete or archive it
  first: the first sync creates its own and net worth would count both.
- **Caisse d'Epargne: assurance vie.** An assurance vie is now imported like a PER: each unit-linked
  fund with its ISIN, quantity and price, plus the euro fund as a separate line, repriced between syncs. Funds the insurer shows without a price date
  take the contract's valuation date. A contract the sync cannot read is listed under
  unsupported instead of failing the sync. No contract number, name or amount is logged.
  **Upgrade:** update the `caisse-epargne-auth` sidecar and the app together; an older app
  refuses the whole sync as soon as you hold one. If you created the contract by hand, delete or
  archive it first: the first sync creates its own and net worth would count both.
- **Wise jars.** Wise's open-banking access only returns current balances, so money in
  jars was missing. A member can now paste a read-only Wise personal API token; Picsou
  imports every jar as a savings account and refreshes its balance by hand, from Sync All
  and on the daily job. Current balances and their transactions keep coming from Enable
  Banking. Jars carry no transactions: Wise refuses statements to personal tokens in the
  EEA and the UK. Migration V131. See [ADR](docs/decisions/2026-11-03-wise-jars-beside-enable-banking.md)
  and [feature note](docs/features/wise-jars.md).

- **Natixis Interépargne (employee savings) sync.** A new Natixis Interépargne tab connects a
  saver space once, with the code Natixis sends by SMS, voice call or e-mail; later syncs, manual
  or in the daily 08:00 job, run unattended on the refresh token Natixis issues, until Natixis
  refuses it and asks to reconnect. Each plan (PEE, PER) becomes an account holding its fund
  lines at the units and unit values Natixis reports, so the balance matches the saver space.
  The operations history comes in as BUY and SELL transactions on the plan, kept off the
  budget, cash flow and categorization. The provider gets its logo. Migration V146 (a `NATIXIS` row in `sidecar_session`). See
  [Natixis Interépargne](docs/features/natixis-interepargne.md).

- **Sign in with your identity provider (SSO).** Set `SSO_ISSUER_URI` and `SSO_CLIENT_ID` to add
  a "Sign in with <provider>" button that works with any OpenID Connect provider (Zitadel,
  Authentik, Keycloak, Authelia, Pocket ID...). It sits alongside passwords: without these
  variables nothing changes. Picsou still issues its own session cookies, Remember Me included,
  and links an account to the provider's identity only, never by email or username. With
  `SSO_ADMIN_GROUP`, a fresh instance can be set up without any password (the first member of
  that group to sign in becomes the administrator), and the group keeps managing who is an admin.
  Invited members can activate with SSO, and from Settings you can link or unlink an identity
  and turn password login off. Sensitive actions such as the data export then re-authenticate
  through the provider. SSO sessions pass through the provider again after
  `SSO_SESSION_REVALIDATE_AFTER` (24 hours by default), and `SSO_IDP_LOGOUT=true` also ends the
  provider session on logout. The data export gains a `linked_identities` table. See
  [docs/features/sso-login.md](docs/features/sso-login.md).
- **CORUM re-logs in by itself and syncs daily.** The CORUM login form gains an opt-in, unticked
  "Remember my credentials (encrypted)" checkbox. Ticked, the credentials are stored encrypted and
  a sync whose session expired logs in again once before reading; a rejected password clears them
  and asks to reconnect, and "Disconnect" forgets them. So does deleting the last CORUM account
  (no CORUM Life account and no SCPI account linked to a CORUM fund left): the
  confirmation names CORUM and the session goes with its credentials. Unticked, nothing is
  stored, as before.
  CORUM now runs in the daily 08:00 sync, in `trigger_full_sync`/`trigger_broker_sync` and in
  `get_sync_status`. Migration V127. See
  [CORUM session and remembered credentials](docs/features/scpi.md#corum-session-and-remembered-credentials).

- **CORUM Life (assurance-vie) sync.** A CORUM login holding a CORUM Life contract no longer
  fails with `PORTFOLIO_INCOMPLETE`: each contract becomes an assurance-vie account, synced with
  the SCPI funds in one all-or-nothing run. Holdings are CORUM's funds (aggregated across
  management pockets, euro fund included); performance uses the contract's net invested amount,
  so it matches CORUM; the account page shows the opening date, 8-year tax date, payments and
  scheduled payment; the contract's operations are imported as transactions (payments as
  investment transfers, coupons as dividends, fees and switches marked "in the contract" and kept
  out of the budget). SCPI units held in the policy count as real estate in the wealth pyramid.
  An existing manual "CORUM Life" account is adopted, or reported instead of duplicated.
  Migrations V124–V126. Deploy the `app` and `corum-auth` images together. See
  [CORUM Life sync](docs/features/corum-life.md).

- **Budget-neutral transactions.** Money moving inside an investment wrapper (coupons, fees,
  switches) can be flagged `budget_neutral`: it stays on the account's ledger and export but is
  left out of budget, cashflow, categorisation and the global transactions view.

- **Precious metals.** A new *Métaux précieux* account type holds physical gold as positions:
  bullion in grams, priced at spot (COMEX `GC=F` converted to euros), and gold coins (Napoléon,
  Krugerrand, Souverain, …) priced at their daily Loomis FXGS (ex-CPoR) quote, premium included.
  It counts in net worth and in the *Alternative* tier. The accounts page's *Métaux* filter now
  lists these accounts only; `OTHER` accounts get their own filter. See
  [Precious metals](docs/features/precious-metals.md). (#448)

- **Trade Republic: password and authenticator login, and a one-field reconnect.** The
  backend accepts a password (1 to 128 characters) in place of the 4-digit PIN, and the new
  `authenticator` flow takes the 6-digit code of an authenticator app through `/auth/complete`.
  `POST /api/tr/auth/reconnect` asks only for the PIN or password and reuses the phone number
  kept in the encrypted session state, which is also shown masked (`maskedPhone`, last two
  digits only) in `GET /api/tr/status`. The PIN is never stored. The daily and MCP syncs never
  start a login: an expired session stays `SESSION_EXPIRED` until the member reconnects. Members
  connected before this change enter their phone number once more. See
  [Trade Republic](docs/features/trade-republic.md).
- **Trade Republic transactions import automatically during the sync.** The sync now also
  fetches Trade Republic's own CSV export through the `tr-auth` sidecar and feeds it to the
  existing CSV importer, so card payments, interest and trades land in TR Cash and the PEA/CTO
  without a manual upload. Rows already imported by hand are skipped. An unavailable export never
  fails the sync. Rows the export states in a currency other than EUR are left out and counted,
  on the manual upload too, instead of being stored as euros. See
  [Trade Republic](docs/features/trade-republic.md).

- **AI categorization over MCP.** `start_ai_categorization` starts the inbox's AI job and
  `get_ai_categorization_status` reports its progress as counters only, under a new
  `budget:ai-write` scope. A scheduler can now run categorization on a local model without a
  browser session. See [Budget + OAuth2 tools in MCP](docs/features/mcp-budget-oauth2.md).

- **Peer loans (receivables between individuals).** A new "peer loan" account type tracks
  money lent to a person as an asset: nominal capital, dated repayments, simple interest,
  an editable forecast and a dated write-off when the loan is closed. The rate can be
  entered monthly or annually, and the detail draws the actual capital against the
  forecast. One account is one loan, identified by its name. A manual cash account linked to it receives the matching
  transfer automatically, so a repayment never reduces net worth; a synced account relies
  on the bank row. A loan can also be created from an existing outgoing transaction, and
  an incoming transaction can be assigned to a repayment. It counts in net worth but never
  as an investment, and there is no risk score. See
  [Peer loans](docs/features/peer-loans.md).

### Changed

- **Smaller first load.** The demo mode and the English, German and Spanish translations no
  longer ship in the main script: the demo is fetched only by demo builds, and a language only
  when it is selected. The entry chunk drops from about 373 KB to 245 KB gzipped. Behaviour is
  unchanged.
- **Unused-file check for the frontend.** `frontend/knip.jsonc` lets
  `bunx knip --production` report unused files under `src/`. German and Spanish strings still
  in English are listed for translators in `docs/features/i18n-untranslated.md`.
- **One session table for ten bank connectors.** Amex, Amundi, Bourse Direct, BoursoBank,
  Caisse d'Epargne, CIC, CMES, CORUM, Fortuneo and Sofidy now share one `sidecar_session`
  table and one sync cycle. Migration V142 copies every stored session, so nobody has to
  reconnect; a CORUM or Sofidy row with an inconsistent failure state is repaired on the way.
  It drops the old tables and cannot be undone, so plan an offline upgrade: stop the app (an
  old app writing a session after the copy loses it), then use the
  [safe release deployment](docs/features/release-deployment.md), which takes a backup first.
  (#337)
- **Banque Populaire sessions join the shared session table.** Migration V147 moves every
  stored Banque Populaire session, regional bank included, into `sidecar_session`, so nobody
  has to reconnect, then drops the old table. The same offline upgrade applies. (#478)

### Fixed

- **American Express: a login blocked by the site's anti-bot fails at once and says so in the log.**
  When Akamai refuses AMEX's login request (HTTP 403, retried silently by the page), the sidecar
  used to wait its full 30 s and log a bare `outcome=timeout`. It now stops after two 403s in a
  row, answers the same retryable `UPSTREAM_UNAVAILABLE`, and logs
  `AMEX login blocked by anti-bot login_post_403=<n> akamai_edge=<bool>`. The timeout warning
  also counts the login responses, so "never answered" and "refused" no longer look alike.
- **Adding a manual transaction wiped hand-entered month-end snapshots.** On a manual ledger account the balance became the sum of the transactions and every snapshot was deleted and rebuilt from the ledger alone, whichever order statements and transactions were entered in. Snapshots now carry their origin and native figure (`balance_snapshot.source`, `native_balance`, migration V150), and statements entered through the month-end modal are ground truth: rebuilds only recompute derived rows, and the balance is anchored on the latest statement plus later transactions. HomeBank, Actual Budget and Finary file imports preserve statements the same way; the first two also anchor the balance on them. Older statements regain protection once re-entered (re-typing the same figure is enough).
- **American Express no longer says its site changed when the login page is just slow.** The
  login form is drawn by a script American Express loads separately, which is sometimes slow or
  fails. The connection now waits longer and reloads the page once; if the page still has no form,
  you are asked to try again ("Impossible de joindre American Express") instead of being told the
  site format changed. That message now only appears when the page loads twice without its fields (#482).

- **Caisse d'Epargne remembers your identifier.** A reconnect after the bank session
  expired no longer asks for the identifier again: the one from the last successful login is
  stored encrypted, like BoursoBank's (migration `V145`). The password and the Sécur'Pass
  approval are still never stored, and "Disconnect" forgets everything. See
  [Caisse d'Epargne](docs/features/caisse-epargne.md#remembered-identifier).
- **Peer loans: invalid repayments are refused instead of silently absorbed.** A manual
  repayment cannot exceed the accrued interest plus the remaining capital (the excess
  used to be written to the cash account while the ledger dropped it, inflating net
  worth); a linked pre-existing transaction still links and the ledger clamps it, since
  no money is created. Standalone write-offs and interest repayments with no accrued
  interest are refused — a write-off is recorded by closing the loan. Backdated closes
  ignore later repayments, transaction dates follow the same bounds as lending dates,
  and history is repaired from the oldest affected date. See
  [Peer loans](docs/features/peer-loans.md).
- **Caisse d'Epargne PER: a buy-in you entered by hand survives the next sync.** The sync used to
  delete and recreate the PER's lines, so a cost entered on a line was lost each time. Lines are now
  updated in place; only a fund the insurer stops reporting is removed.
- **The Finary file import reaches the preview again.** The upload was sent as JSON
  (`{"file":{}}`) instead of multipart, so the file was lost and the server answered
  415 Unsupported Media Type.

- **Crypto coins outside the built-in list get a price.** NEXO and CRO are now priced
  ([#419](https://github.com/Cloeille/picsou-finance/issues/419)). Beyond them, a coin held in a
  crypto account that Picsou does not know yet is looked up on CoinGecko and remembered once it is
  identified, provided Yahoo Finance does not quote the same symbol as a stock and one coin clearly
  dominates that symbol. The lookup runs with the hourly price refresh, the startup backfill or an
  exchange sync, never while a page loads, so a newly held coin is priced from the next one of
  those. An ambiguous symbol such as ONE stays unpriced and is logged. A refused
  symbol is asked again after 24 hours, an undecided one (provider down or rate-limited) after
  15 minutes; these windows are kept in memory, so a restart asks again. Past daily snapshots
  keep their recorded values.
- **Budget: the allocation stock is valued in euros.** The stock donut and the Overview total
  added each account's stored balance as if it were euros: a USD account counted its dollars, an
  account with a ticker its coin quantity, and an account with holdings the last stored figure
  rather than the live value of its holdings. Revolut pockets and money-boxes were also counted on
  top of their wallet, whose balance already includes them. `AllocationService` now uses the same
  EUR valuation as the dashboard (`liveBalanceEur`); a sub-account is counted in its own class and
  the same amount, at most what is left of the wallet, is taken out of its wallet's, so a money-box
  shows as savings and nothing is counted twice. A sub-account in its wallet's own class stays in
  the wallet, a negative one moves nothing, and an account that is skipped is not valued, so a
  failing price lookup on it no longer breaks the view. Contributions are unchanged.
- **A co-owned loan shows its real repayment progress.** The dashboard's liabilities card
  compared the member's share of the remaining capital to the whole borrowed amount, so a
  half-owned 200,000 EUR loan with 150,000 left showed 62.5% repaid instead of 25%. Progress
  now uses the loan's own figures whatever the member's share, including a zero share. See
  [Ownership shares](docs/features/account-ownership-shares.md).
- **The wealth pyramid counts the same accounts as the dashboard.** A Revolut pocket was
  added again on top of its wallet, whose balance already holds it, and hidden accounts still
  counted. Both moved total assets away from the dashboard's figure for the same money and skewed
  the safety net and the score. The pyramid, its MCP tool and the projection built on it now skip
  pockets and hidden accounts, as the dashboard does; the property side follows, so a hidden
  property and a hidden loan account no longer enter the property tier's net value or the LTV.

- **Caisse d'Epargne: a long-held current account no longer fails the import.** The sidecar
  read the whole transaction history and refused it past 1,000 rows (`UPSTREAM_FORMAT_CHANGED`).
  It now asks for rows ordered by date and stops paging past the last 365 days when they come
  newest first; older rows already imported stay. (#397)

- **The account export dialog says "2 accounts selected".** Its count key used the legacy
  `_plural` suffix, which i18next ignores, so every language showed the singular form.

- **Trade Republic bond values no longer use percentage quotes as euro prices.** EUR bond
  ticker prices are divided by 100. Non-EUR or unknown bond currencies keep the position's
  current price empty and value it at its average buy-in. A sync updates current holdings and
  today's snapshot; earlier daily snapshots keep their recorded values.

- **Loan monthly payments count the insurance once.** When the monthly payment is left empty,
  the dashboard's liabilities card now adds the insurance to the computed annuity, as the loan
  page does. The XLSX export's monthly total no longer adds the insurance on top of an entered
  payment, and no longer shows only the insurance when the payment is empty. See
  [Loans](docs/features/loans.md).

- **"Financial wealth" no longer includes real estate.** The dashboard's financial mode
  only excluded checking accounts and loans, so a property made it read the same as gross
  wealth. It now also leaves out real estate, physical precious metals and `OTHER`
  accounts; SCPI shares stay in as exchangeable securities. The history curve and the
  distribution donut follow the same filter, with donut shares recomputed over the
  filtered total.
  ([#445](https://github.com/Cloeille/picsou-finance/issues/445))

### Changed

- **Existing Windows checkouts must refresh the Docker entrypoint after upgrading.**
  `.gitattributes` now forces LF on `*.sh`, but Git only rewrites files it checks out. On a
  checkout created before this change, run `git checkout -- docker/entrypoint.sh` once;
  otherwise the CRLF shebang still makes the container fail at exec with
  `no such file or directory`.
- **Diversification leaves out lines classified outside equity.** A holding whose wealth tier
  (your override, or the provider's) is not equity — for example a money-market ETF set to
  safety net — is no longer counted in the sector and geography breakdown, matching the
  wealth pyramid.
- **Secret generation moved from shell into the app.** `SecretBootstrap`, a Spring Boot
  `EnvironmentPostProcessor`, resolves or generates `JWT_SECRET` and `CRYPTO_ENCRYPTION_KEY`
  under `PICSOU_SECRETS_DIR` (`/data/.secrets` in the image) with the same rules as the old
  entrypoint: env var first, then the file, never regenerated. The entrypoint no longer touches
  secrets. The app no longer generates a database password: it reads `POSTGRES_PASSWORD`, else
  an existing `postgres_password` file, else uses `picsou` like Compose. A standalone
  `docker run` without `POSTGRES_PASSWORD` and without that file now uses `picsou`, so set
  `POSTGRES_PASSWORD` there. **Bare metal:** `backend/scripts/picsou-init.sh` is gone; set
  `PICSOU_SECRETS_DIR` (for example `.local/secrets`) and the app creates the two keys on
  first start; the database password stays `picsou` unless you set one.
- **Spring Boot serves the web app; nginx only forwards.** The built SPA, its caching, gzip and
  every security header now come from the backend (`SPA_LOCATION`, `/app/spa` in the image).
  nginx keeps client-address and port forwarding and the long timeouts. HSTS has a single
  emitter, so the OAuth2 endpoints no longer send it when `HSTS_ENABLED` is off. Only the
  hashed files under `/assets/` stay cached for a year; `index.html` and the unhashed public files
  (`/favicon.svg`, `/theme-init.js`, `/providers/*`) are now revalidated on each load. See
  [the ADR](docs/decisions/2026-11-03-spring-serves-the-spa.md) (#342).
- **One command per task for contributors (#344).** A root `Makefile`: `make dev` starts
  PostgreSQL, the backend and Vite, `make test` runs the backend, frontend, e2e and sidecar suites, `make build`
  builds the images, `make release VERSION=x.y.z` checks the CHANGELOG and pushes the tag.
  CI calls the same targets, and `CONTRIBUTING.md` is the one place that lists commands.
- **Trade Republic moves to the shared sidecar session table; members reconnect it once.**
  The old refresh route no longer works, so stored Trade Republic sessions are dropped by
  migration V149. Until a member signs in again, their Trade Republic balances and holdings stay
  frozen at the last sync, and the daily sync lists Trade Republic as not connected
  (`SKIPPED_NOT_CONNECTED`), not as needing re-authentication; the Trade Republic tab says the
  accounts are no longer updated. Each member signs in again once, with phone number and PIN, and
  confirms in the Trade Republic app (a 4-digit code if Trade Republic asks for one). Syncing then queues
  in the background like the other banks, and an interrupted sync is recovered at startup.
  See [Trade Republic](docs/features/trade-republic.md).

- **Sidecar URLs live under one `app.sidecars` map.** `app.bourso-auth.url` and its 12
  siblings are now `app.sidecars.<service>.url`. The environment variables (`BOURSO_AUTH_URL`,
  `TR_AUTH_URL`, …) and their defaults are unchanged, so a Docker or Helm install needs nothing.
  Only an install that set the old Spring property itself must rename it: in its own YAML,
  as `-Dapp.bourso-auth.url`, or through relaxed binding (`APP_BOURSO_AUTH_URL` becomes
  `APP_SIDECARS_BOURSO_AUTH_URL`). The URLs now come only from the packaged `application.yml`, with no
  fallback in code: an install that replaces it through `spring.config.location` must copy
  the `app.sidecars` block, or the backend stops at startup naming the missing key. Behind it, the backend talks to the ten `detail`-code connectors through one client and
  one error-code enum; stored `last_sync_error` values are unchanged (#336).

- **Caisse d'Epargne: a failed account import says where it failed.** The sidecar's
  `accounts fetch failed` line now names the step (synthesis, transactions,
  serialisation) and the cause (the bank's HTTP status, an oversized answer, or the
  transport error class such as `ReadTimeout`). No URL, body or token is logged (#397).

- **One sync-provider table in the frontend.** The browser-sidecar connectors are now
  entries in `features/sync/providers.ts` driven by generic `useProvider*` hooks, so adding
  one no longer means copying five hooks. Mutations that refresh queries go through
  `useInvalidatingMutation`. The add-account modal reuses the Sync page's forms instead of
  copies, and error banners and chart axes use shared pieces (`AlertBanner`, `AXIS_PROPS`).
  No visible change. See [frontend conventions](docs/conventions/frontend.md).

- **Bank connectors are opt-in.** `docker compose up` now starts only the app and the
  database: no connector image is pulled or run until you enable it, which saves up to
  about 7.6 GB of images and 590 MB of idle RAM. Enable the banks you use with
  `COMPOSE_PROFILES` in `docker/.env`, for example `COMPOSE_PROFILES=bourso,revolut`, or
  `all-connectors` for every one. Profiles: `amex`, `amundi`, `bourse-direct`, `bourso`, `caisse-epargne`, `cic`, `cmes`, `corum`, `degiro`, `fortuneo`, `revolut`, `sofidy`, `tr` (Trade Republic).
  `APP_SIDECAR_API_KEY` is now required only when a connector is enabled. Syncing a bank
  whose connector is off shows that bank's usual "unavailable" error.
  **Migration** for an existing install: add `COMPOSE_PROFILES=all-connectors` to
  `docker/.env` (or list only your banks) before the next `pull` / `up -d`. Edit an existing
  `COMPOSE_PROFILES` entry instead of adding a duplicate. If you use TLS, include `tls` in
  that same list. Connectors keep running after the upgrade either way, but without the
  profile Compose stops pulling, recreating or stopping them. If you list only some banks,
  stop connectors you left out: `docker compose -f docker/docker-compose.yml rm --stop --force
  <bank>-auth …`. Otherwise they keep running and the app still syncs through them;
  `up -d --remove-orphans` and `down` do not stop them. `all-connectors` needs no extra
  step. Disabling a bank later works the same way: remove it from the list, then
  `rm --stop --force` its service.
  Connection failures handled by the shared translator, Fortuneo adapter, and Revolut scheduled
  sync log one-line warnings without repeated stack traces. Trade Republic scheduled sync and
  Revolut progress polling still log their errors with stack traces.

- **One CI job for every bank connector.** The 13 copy-pasted sidecar jobs are now one
  matrix built from the `services/*-auth` folders, shared with image publishing, so adding a
  connector touches no workflow file. A change to one connector tests only that connector.
  Every connector's tests are stdlib `unittest` modules next to its code; the Revolut tests
  moved off pytest, and nine BoursoBank transaction tests that CI never ran now run.
  See [testing conventions](docs/conventions/testing.md#sidecar-tests).

### Removed

- **Unreachable frontend code.** `PortfolioView`, `CashflowTab`, `types/app.ts`, thirteen hooks
  and helpers and three constants with no caller, the API functions only they called, the
  Trade Republic sync-progress client stub (the backend never served it) and 94 translation
  keys nothing reads. No screen changes.

- **Split Docker stack.** The root `docker-compose.yml`, `backend/Dockerfile`,
  `frontend/Dockerfile`, `frontend/nginx.conf`, `frontend/picsou-realip.conf`, both
  `Dockerfile.dev` and `backend/watch-and-compile.sh` are gone; they duplicated the
  supported stack and still installed with npm. `docker/docker-compose.yml` is the only
  stack and `docker/nginx.conf` the only nginx config. The supported stack retains
  main's shared sidecar bases and explicit proxy trust configuration. **Migration** if you ran
  `docker compose up` from the repository root:
  1. Dump the database: `docker compose exec db pg_dump -U <user> <db> > picsou.sql`.
     The old stack's volume is `<checkout-dir>_pgdata`; the new one is `docker_pgdata`.
  2. Copy the root `.env` to `docker/.env` (the old stack read `./.env`). Keep
     `JWT_SECRET` and `CRYPTO_ENCRYPTION_KEY`: without them the new stack generates
     fresh ones and the stored bank secrets no longer decrypt.
  3. Start `docker compose -f docker/docker-compose.yml up -d db`, load the dump with
     `docker compose -f docker/docker-compose.yml exec -T db psql -U <user> <db> < picsou.sql`,
     then `up -d`. The app is now on port `8080` instead of `5173`.

  For local development, run the backend with `mvn spring-boot:run -Dspring-boot.run.profiles=dev`
  and the frontend with `bun run dev` (CONTRIBUTING.md).
- Unused frontend scaffolding for self-service login deletion, its demo handler, and
  draft documentation. No available screen or backend endpoint is removed.

### Added

- **Helm chart.** `charts/picsou` deploys the app, every sidecar and an optional
  single-instance PostgreSQL on Kubernetes, with network policies that mirror the Compose
  isolation and a pre-upgrade Job that migrates and verifies the schema before the app is
  replaced. TLS terminates on the cluster's Ingress or Gateway. CI publishes it to
  `oci://ghcr.io/cloeille/charts/picsou` with every release, and as a pre-release pinned to the
  commit's images with every push to `main`.
  See [feature note](docs/features/helm-chart.md).

- **SCPI positions over MCP.** An MCP client can now record a SCPI account's share count,
  subscription and withdrawal prices and distribution with the new `set_scpi_position` tool
  (`accounts:write`). It goes through the same service as the account form, so the balance is
  still the withdrawal price times the share count, and a call never detaches a CORUM or Sofidy
  fund. `get_account` already returned the position, so reading needs no new tool.

- **Caisse d'Epargne home loans.** A home loan listed in the synthesis was reported as
  unsupported. The sidecar now reads its detail from the bank's home-loan app (amount borrowed,
  rate, installment, insurance, first and last due dates) and imports it like a personal loan.
  A property you linked the mortgage to stays linked when the loan syncs again. A loan due on
  the 31st keeps that due day in its schedule, even after a shorter month, and a detail with
  figures out of range, or amounts too large to store, leaves only that loan's details aside
  instead of failing the import. Personal and home loans accept up to 600 monthly
  installments (50 years); longer durations are refused before calculating insurance,
  so they cannot block the other accounts' import.

- **Received dividends are recognised.** When a dividend lands on a compte-titres or a PEA,
  Picsou matches it to the dividend history it already holds, marks it as a dividend and files
  it under capital income. `GET /api/dividends/received` lists them, with the same id as the
  forecast line they fulfil, including a dividend you entered by hand without a ticker. A
  deposit that merely has a similar amount, or shares one word with a holding's name, is left
  alone, and so is a category you picked yourself, including one chosen when adding or editing
  a transaction by hand. Fortuneo and BoursoBank dividends are recognised as soon as their sync
  finishes, a later Fortuneo or Finary sync keeps the dividends it already recognised, and
  London lines quoted in pence are matched in pounds. When Fortuneo later reports the row as
  something other than a dividend, it leaves capital income.

- **Instance-status alert for admins.** An admin sees a pop-up when a sidecar the household
  uses does not answer, or still runs an image from before the shared base images (typically
  a build that failed because `sidecar-python` or `sidecar-chromium` was missing), with the
  commands that fix it. The same pop-up announces a newer Picsou release, read from GitHub at
  most once every 6 hours; `APP_UPDATE_CHECK_ENABLED=false` turns that call off. See
  [feature note](docs/features/admin-instance-status.md).
- **BoursoBank assurance vie.** Contracts listed on the dashboard are now synced as
  `ASSURANCE_VIE` accounts: unit-linked supports as holdings (ISIN, units, buying price, latent
  gain), the euro fund in the cash balance, reconciled against the contract valuation. They were
  silently skipped before: their links have no trailing slash. A row is read as the euro fund only
  without units, ISIN, quote link or price; an unreadable cell or quote link stops the sync
  instead. A support's ticker comes from its quote link's path, never from its query or
  fragment.
- **Caisse d'Epargne in *Sync all*.** The dashboard's *Sync all* modal lists Caisse d'Epargne
  like the other session connectors: a live session syncs in place, an expired one opens the
  Caisse d'Epargne tab, where the keypad and Sécur'Pass login run, and *Sync all* skips it.
- **Reconnect from stored credentials.** A session panel can offer a *Reconnect* button that
  logs in again with the credentials stored at the last login, then runs the second factor
  as after a typed login, with the user there to approve it. CIC uses it: its daily
  confirmation no longer means retyping the customer number and password, and the *Sync all*
  row of a lapsed CIC session opens the tab with the reconnect already started.
- **CIC savings accounts.** A browserless `cic-auth` sidecar reads the CIC customer site and imports
  the current and savings accounts (Livret A, LDDS, PEL…) that the PSD2 connection does not return,
  balances only. CIC asks for a mobile confirmation at least once every 24 hours, so the daily sync
  only goes through within a day of the last confirmation. It is listed in the dashboard's
  *Sync all* modal, which opens the CIC tab when the session has lapsed.
  After a complete fetch, an account CIC no longer lists is closed at zero, with a zero balance
  and snapshot. The account is kept so it can be imported again if it reappears.
  Its last balance no longer counts toward net worth.
  Deleting its last account removes the session and credentials and revokes pending logins,
  including a confirmation already in progress or a stored-credentials reconnect still reading
  its password. Unreadable account rows and unrecognized tables containing balances fail the
  whole import. Contract links without balances are skipped in unnamed or unsupported tables.
  Account-number markers and nonempty balance cells in those tables also fail the import,
  including bare numeric balances on any element carrying the balance class.
  Unknown-category errors name only the category, limited to 60 characters, so product titles
  containing holder names or balances do not reach logs. Skipped-category log entries also
  limit each category to 60 characters. Plain-text balances, including dollar
  and pound symbols, and account data in unrecognized table or row blocks cannot be silently dropped.
  Summary totals, promotions, and grey-text elements outside tables or rows are ignored.
  Complete document and table endings and unique account-row fields remain required; category
  reporting distinguishes missing tables from present empty ones before a snapshot is certified.
  Uppercase currency codes are accepted before or after the number, as are currency
  symbols, including whole-number amounts; `EUR` also accepts lowercase.
  Ordinary words such as `ils`, uppercase offers such as `TOP 10` or `ALL 3 offres`,
  and help text such as `SOS 112` or `SOS 24h/24` in layout tables do not block imports.
  Only the ambiguous currency prefixes `TOP`, `ALL`, and `SOS` in layout tables and
  unknown-category captions or rows require decimal punctuation or at least four digits;
  short offer prose such as `TOP 3` and `ALL 4 YOU` does not block imports. Other recognized
  prefixes also detect small whole-number balances such as `EUR 0`, `EUR 12`, `eur 999`, and
  `USD 500`. Number-first amounts and currency symbols still count there.
  Unknown rows with bare French decimal amounts or numeric amounts followed by the whole
  currency word `euro` or `euros` (case-insensitive) outside the title fail closed,
  even without a balance class or currency symbol. Balance-free offer text mentioning Europe
  or "Montants en euros" no longer blocks imports. Advertised percentages such as
  "À partir de 2,99 % TAEG" and "Taux annuel : 3,50 %" also preserve imports when no
  account markers or balances are present. Each decimal is checked separately, so a percentage
  cannot hide a bare decimal balance before it, including in a preceding cell.
  Account endpoints collect categories during
  validation so the full page is preprocessed only once. Money nested in product titles
  is detected when it includes decimal punctuation, a symbol, or grouped thousands such as
  `1 234 EUR`; a title such as `Contrat 2024 USD` remains a link.
  Malformed title markup cannot hide whole-number balances, including when an enclosing end
  tag or the next cell implicitly closes the title. Markers and both text
  variants are collected in one HTML pass per fragment.
  Numeric runs are scanned once to avoid quadratic retries on long text without currency.
  The merged parser retains regression coverage for captionless rows with account markers or
  balances, script text with dollar signs, and bounded category diagnostics.
  These checks also run with the shared authentication routes and sidecar health contract.
  The log-privacy test captures rejected pages from the shared client logger.
  Comments and script and style bodies are excluded with an HTML parser before table and
  marker detection. Fake script or style openings inside comments or attributes cannot hide
  accounts from either account response or category discovery. JavaScript
  replacement strings, class references, and CSS selectors do not
  block imports. Alphabetic currency tokens are checked against ISO 4217 codes, so footer text
  such as `© 2026 CIC` does not block imports. Currency prefixes must be whole words, so French
  dates such as `31 mars 2026` in layout tables do not block imports either.
  Account and balance markers must be class tokens
  on actual elements; commented markup, attribute text, and partial class names are ignored.
  Balance text is extracted with an HTML parser, so amounts in comments or quoted attributes,
  including values containing `>`, do not block valid imports.
  Truncated pages, renamed account tables, and rows outside the parser's selectors fail
  without changing balances or snapshots. Contract tables cut off before any account markers
  also fail. Complete pages containing only checking accounts remain valid.
  Completion has its own 10-attempt quota per IP per 15 minutes,
  separate from the five password checks shared by initiate and reconnect.
  Savings captions accept typographic apostrophes. Savings labels with accents or typographic
  apostrophes are recognized. The CIC panel is now translated into German and Spanish.
  A wrong SMS code can be corrected without another login, and expired attempts have their
  pending passwords cleared every minute.
  Rejected credentials make the session inactive and require credential entry, including after an
  explicit reconnect, without erasing a newer login's password. Expired sessions stay in *Sync all*
  before their first import. MCP `get_sync_status`
  reports CIC progress and reconnection requirements. Terminal polling failures withdraw the phone
  confirmation, with HTTP 429 and 5xx reported as upstream unavailability.
  See [docs](docs/features/cic-banking.md).
- **Crédit Mutuel / CIC Épargne Salariale sync.** A browserless `cmes-auth` sidecar reads the
  saver's space (www.creditmutuel-ere.fr) and imports each plan (PEE, PEG, PERCOL) with its funds:
  units, unit value and gain. The login is confirmed once, in the bank's app or with a code
  received by SMS. While the site remembers the device, the daily sync logs in again with the
  stored credentials without asking; once it asks for a new confirmation, the sync reports the
  session as expired and the saver reconnects from the CMES tab. A plan the site no longer lists
  is closed at zero instead of keeping its last balance. Each plan's id comes from its full
  label alone, so it stays the same when another plan opens or closes; an account created with
  an earlier id moves to the new one with its history only if it also carries that plan's name,
  so a closed plan's history never passes to another plan of the same family. It is listed in the dashboard's
  *Sync all* modal, MCP `get_sync_status` and `trigger_broker_sync`, and the admin
  instance-status check like the other session connectors. Deleting its last account also
  removes the stored session and credentials, and cancels a login still waiting for the
  phone, so a late approval stores nothing. A plan deleted under its new id stays deleted
  even while an account from an earlier id is still there.
  See [docs](docs/features/cmes-epargne-salariale.md).
- **Shared sidecar base images.** All sidecars now build on three shared images,
  `sidecar-python`, `sidecar-chromium` and `sidecar-camoufox` (`services/base`),
  from one common pin set. A Docker
  install downloads and stores Chromium and the Python packages once instead of once per
  sidecar. AMEX and Revolut share the Camoufox base. All three bases retain
  Python 3.12 for compatibility with the pinned native dependencies. See
  [ADR](docs/decisions/2026-10-21-shared-sidecar-base-image.md).
  Deployment and admin-status documentation retain CIC's connection details alongside
  the shared Camoufox base for AMEX and Revolut.
- **Upcoming dividends in Budget.** The Budget overview shows the capital income expected in
  the next 60 days: dividends of listed shares and ETFs, forecast from their payment history,
  and SCPI distributions, from the annual distribution per share and the frequency you enter
  on the SCPI position. Amounts are gross estimates, weighted by your ownership share; a
  dividend paid inside a PEA, an assurance vie, a PER or an employee savings plan, or a
  reinvested SCPI distribution, is listed but left out of the total, since it stays in the
  envelope. Dividend histories are refreshed once a week, on a six-day cutoff so the Sunday
  pass actually hits, from Yahoo Finance, completed by Nasdaq for Nasdaq-listed stocks (real payment dates and dividends
  already declared), and never while prices are rate-limited, so opening Budget sends no
  request. A failed refresh keeps the last forecast. The 60-day window is the payment date
  when one is known, otherwise the ex-date. A new default income category, *Revenus du capital*, is added for every member.
  The page of a compte-titres or a PEA lists its dividends for the next 12 months, with the
  ex-date and the payment date of each; the payment date is learned from your past dividend
  transactions on that line and shown as unknown when there are none.
  `GET /api/dividends/upcoming` exposes the forecast. See
  [ADR](docs/decisions/2026-10-20-dividend-forecast-weekly-yahoo-history.md) and
  [feature note](docs/features/dividend-forecast.md) (#244).
- **SimpleFIN bank sync.** A member can paste a one-time setup token from SimpleFIN
  Bridge. Picsou claims it, stores the access URL encrypted, and imports account
  balances and posted transactions alongside Enable Banking, by hand, from Sync All
  and on the daily job. Only `beta-bridge.simplefin.org` is contacted. Accounts
  arrive as checking accounts, like Enable Banking's; set a savings account or a
  credit card in the account form and later syncs keep that type. Pending
  transactions and non-ISO currencies are skipped. There is no institution search:
  banks are linked on SimpleFIN Bridge, then one token is brought back. See
  [ADR](docs/decisions/2026-10-04-simplefin-beside-enable-banking.md) and
  [feature note](docs/features/simplefin-sync.md).
- **You can connect a Caisse d'Epargne account and sync it on request.** From the Sync page or
  the add-account window, you enter your identifier, click your own digits on the bank's
  keypad shown in a pop-up, then approve in Sécur'Pass. Picsou never sees your password and
  never stores it: it keeps only the encrypted bank session. A new internal
  `caisse-epargne-auth` container imports the current account, the Livret A and the LDDS (each
  its own account) with their transactions. A PER can import its owned unit-linked positions
  and its separate euro-fund balance. Available EUR market quotes update the unit-linked value
  without a bank sync; an unquoted line retains its last bank valuation. The euro fund stays
  fixed until the next sync. Unknown acquisition costs are not reported as investment gains,
  and current quantities are not projected into past ownership. The PER detail is read from the
  insurer with its own short-lived token; if it cannot be read, only the PER keeps its last
  values and every other account still syncs. Mixed euro-fund classification still requires
  live verification. A personal loan comes in as a debt, with its amount, rate, monthly
  payment and repayment schedule filled from the bank. On the current account, the loan payout
  is marked as an internal transfer and each installment as a "Crédit" expense. A
  deferred-debit card shows as a credit card account holding the amount still to be debited,
  and its monthly settlement is marked as an internal transfer so it is not counted twice. Home
  insurance and other contracts are listed as not supported and are not imported. Nothing
  syncs automatically. Disconnecting deletes the stored session in Picsou but does not end the
  session at the bank, which stays open until it expires. Enable Banking is unchanged for
  Caisse d'Epargne accounts.
- **An individual retirement plan (PER) has its own account type.** It used to be entered as
  an assurance-vie or as employee savings, which misdescribed it. A PER holds unit-linked
  lines and a euro fund like an assurance-vie, counts as equity in the wealth pyramid, sits
  under Stocks on the accounts page, and records its opening date.
- **A CORUM or Sofidy sync now creates your SCPI accounts.** You no longer create one
  account per fund and type the provider's fund code first. A fund without an account gets
  one, named after the fund, with its shares and withdrawal value. A manual SCPI account
  with the same name is linked instead of duplicated. The sync panel says what each fund
  became ("3 funds found — 2 accounts created, 1 updated"), and a sync that found funds but
  updated nothing is no longer shown as a success. "Ignore this fund" on a SCPI unlinks it
  and keeps later syncs away; deleting the account does the same, so it is not recreated.
- **Release upgrades rehearse database migrations before replacing the running API.**
  `docker/deploy.sh` retains a PostgreSQL backup, restores it into a temporary database,
  and runs the candidate image's complete Flyway chain there before touching the live schema.
  The same pinned image migrates and verifies the live database before cutover. Readiness
  requires a real unauthenticated `/api/auth/me` response, not a static frontend HTTP 200.
  Missing lower-numbered migrations, checksum mismatches, untracked manual DDL, and a missing
  label in any mapped PostgreSQL enum fail closed, with a redacted diagnosis naming the migration,
  table or enum. The script refuses a Compose project without existing `db` and `app` containers
  (`--fresh` for a first install), records the previous app image, and checks free disk space.
  Rollback and incident reconciliation remain explicit operator actions.
- **You can choose to send anonymous crash reports and usage counts to the Picsou developers.**
  It is off by default and only exists when the instance sets `APP_TELEMETRY_DSN`; without it
  nothing changes. An admin is asked once, with the exact list of what is shared and what never is,
  and can switch it off at any time in Administration — sending stops immediately. Reports carry
  no amounts, account names, IBANs, emails or identifiers, are scrubbed in the browser and again on
  your server, and reach the collector through your own server so your IP address is never seen.
  See `docs/features/telemetry.md`.
  Error messages are discarded rather than regex-scrubbed. The browser SDK closes on logout,
  and the server tunnel forwards asynchronously with bounded concurrency and per-user limits.

- **An MCP client can refresh every existing connector and read whether one needs a new login.**
  `trigger_full_sync` runs the same per-member sync as the 08:00 job and returns one line per
  source, so a failed bank or a broker that needs reauthentication is named instead of hidden
  behind a success sentence. The older trigger tools are filters over that same list. A second
  trigger for the same member within 15 minutes, or a fifth in a day, answers with how many
  minutes to wait and does not call the banks. `get_sync_status` (`sync:read`) reports the last
  sync time and the reauthentication flag without starting a sync.

- **An AI app connected over MCP can triage your recurring payments.** It could list the
  subscriptions the detector found but not act on them. It can now confirm or ignore a
  suggestion, undo a silent auto-confirm or acknowledge a price change, declare a series
  the detector missed, correct or delete one, and re-run detection, under a new
  `budget:recurring-write` permission you grant explicitly. Ignoring keeps the series, so
  detection never suggests it again. The same app can also read the recurring activity
  feed and calendar, spending by category and per category, and cashflow and its money
  flow for the current pay cycle or the year to date. It can dry-run a categorization rule
  before creating it; the preview writes nothing. Both the per-category spending detail and
  the rule preview require the budgeted-transactions permission, because both reveal your
  transactions. The calendar includes credit-card payments only for an app that may also
  read your accounts.

- **An AI app connected over MCP can read your wealth analysis.** It could list accounts
  and balances, but had to recompute allocation, diversification or a loan schedule from
  raw data, and could get them wrong. Fourteen read-only tools now return what the
  analysis pages show: allocation, wealth pyramid, diversification, projection,
  allocation targets, essential-expense estimate, savings suggestions and interest,
  real-estate summary and valuations, loan summary, realized P&L, crypto exchange
  positions and ETF composition. Whole-wealth views need the new **Wealth analysis**
  (`analysis:read`) permission on the access key; views of a single account use the
  existing accounts permission, and ETF composition the prices one. Nothing can be
  changed through these tools
  ([#177](https://github.com/Cloeille/picsou-finance/issues/177)).

- **The sync page is reachable from the profile menu.** `/sync` had no entry in the
  desktop sidebar; it was only reachable from the dashboard sync dialog or by typing the
  address. The profile menu now lists it beside Administration and Sign out, in both
  sidebar styles, and highlights it while you are on that page. In the classic style the
  menu now opens below the profile button when the window is tall enough, and flips
  above it otherwise; the default style keeps it opening upwards because its profile
  sits at the bottom of the screen.

- **Import HomeBank iOS and desktop history from `.hbk`, `.hbexport` or `.qif`.**
  Review the source accounts, transactions, payees and notes, then map accounts and
  budget categories before confirming. Amounts, currencies and calendar dates are
  kept as exported. The import is atomic, repeated source IDs are skipped, and
  internal transfers and opening balances do not inflate spending or income.
  Desktop QIF requires an explicit currency, preserves category splits and
  transfer legs, and derives new balances from the exported history. Native iOS
  exports retain password-protected import. Desktop `.xhb` XML is not supported.
  Importing again into an existing manual account refreshes its balance and
  history. QIF dates may be year-, day- or month-first, and a transfer to an
  account missing from the file is imported as a plain row.

- **Crypto holdings show the coin's logo next to their ticker.** A position is easier to
  recognise at a glance than by reading its ticker. The mark comes from CoinGecko, which
  already prices the same coins, and a whole page resolves in a single request — nothing
  is stored and no account is required. A coin with no logo, a provider that is down, or
  an image that fails to load all leave the ticker exactly as it was, so nothing
  disappears when a mark cannot be fetched.
- **Stocks and ETFs show their company or fund logo next to their ticker too**
  ([#162](https://github.com/Cloeille/picsou-finance/issues/162)). Each mark is read once per
  ticker from its Yahoo Finance quote page, in the background after the hourly price refresh,
  and stored in the database, so the browser only ever loads it from Picsou and a rebuild
  loses nothing. It never runs while a page renders and never gets ahead of the prices: if
  Yahoo answers with a rate limit, the logo pass stops and waits. A share with no logo shows
  its ticker exactly as before, and a logo is kept when a position is sold, since another
  account or member may hold the same share. Set `INSTRUMENT_LOGOS_ENABLED=false` to stop new
  lookups; logos already stored keep showing.

- **SCPI positions can be synced from a CORUM real-estate contract.** A CORUM
  contract now fills the SCPI accounts you created by hand, through a Chromium
  sidecar like the other brokers — the login is a client id and a password, with
  no captcha and no second factor. Each fund in the contract becomes one
  position, matched on the fund code you enter in the SCPI form, so a two-fund
  contract is not flattened into a single account. The quantity and the value
  come from the **withdrawal** price, not the figure CORUM displays: CORUM shows
  the subscription-side price, which carries the entry fee — about 12% of the
  position. The sync never creates an account, and the sidecar is read-only: no
  order, no subscription, no redemption. A client space holding more than one
  real-estate contract is refused rather than guessed at; CORUM Life and PER are
  insurance, not shares, and are not read.
- **A Sofidy client-space connection keeps your SCPI shares up to date.** The
  Espace Associé connection fills the share count and the withdrawal price of the
  accounts you linked to a Sofidy fund, at the withdrawal value — the same rule the
  manual form uses, so a share is never worth more than it could be sold for. The
  login takes two steps: Sofidy emails a six-digit code and the session opens once you
  type it. Neither the password nor the code is ever stored, only the encrypted
  session. A fund with no linked account is skipped, and a fund whose price Sofidy has
  not published yet updates its quantity while leaving its balance alone. A fund
  Sofidy no longer lists has been sold, so its account is closed instead of keeping
  a balance you no longer hold — which is also what makes a full exit syncable. A
  figure Sofidy does not quote no longer overwrites what you entered by hand, and
  a sold position is written at a zero balance even when no withdrawal price is
  published for it.

- **Bring your history over from Actual Budget.** Upload the budget `.zip` exported
  from Actual (or its `db.sqlite`) on the sync page, review its accounts, categories and
  latest transactions, choose where each account and category goes, then confirm.
  Amounts, dates, payees and notes come across as Actual shows them; split
  transactions arrive as their parts, deleted rows stay out, and transfers between
  your accounts and starting balances never count as income or spending. Importing the
  same file again adds nothing, and a file that fails any check writes nothing. Importing
  a newer export keeps the accounts the import created in step with Actual: transactions
  you deleted, split or moved there follow, and the confirmation says how many will be
  added, deleted and moved first. A large deletion has to be confirmed by typing its count.
  Accounts you created yourself, and accounts created for another Actual budget, only ever
  gain new transactions. Loan accounts can't receive an Actual import.

### Changed

- Upgrade Playwright to 1.64.1 in both shared browser sidecar bases, including
  the bundled Chromium. Camoufox remains on package 0.4.11 and Firefox
  152.0.4-beta.30. Browser updates still require the offline image smoke tests.

- **Sidecar URLs are set only in `application.yml`.** Compose and `docker/entrypoint.sh` no longer
  set any `*_AUTH_URL`; `application.yml` holds every default. A `*_AUTH_URL` in your `.env`
  still overrides it. The image's old `TR_AUTH_URL`/`REVOLUT_AUTH_URL` loopback fallbacks
  are gone; they pointed at no process since the sidecars left the image. The `dev` profile
  now gives every connector its own `127.0.0.1` port: Amundi 8003, CMES 8009, Revolut 8010,
  DEGIRO 8011, CIC 8012 and AMEX 8013 were missing and fell back to Docker names that do
  not resolve outside Compose.

- **Sidecars share their plumbing.** The bank sidecars' key check, health endpoint, request
  log, log sanitising and pending-login store now live once, in `services/base/picsou_sidecar`,
  and CIC and Crédit Mutuel share one login client. AMEX answers a wrong sidecar key with
  `{"detail": "UNAUTHORIZED"}` like the others and closes the browser for a retryable code
  when a full pending pool prevents it from keeping the attempt. Sofidy now uses the shared
  request log, which omits the method and response status. Refused shared-key requests
  log no caller path; authenticated paths are control-sanitized and capped at 200 characters.
  Pending stores reject expired completions immediately and reclaim expired capacity when
  full; parking with room available does not wait for unrelated resource cleanup.
  A retryable code that cannot be parked answers 503 and releases its resources.
  Every sidecar trims its configured
  API key before comparing it, escapes control characters in its whole log line and keeps its
  pending-login sweeper running after a failed sweep. Crédit Mutuel
  withdraws the phone confirmation when the bank answers an unknown state, as CIC did. Code
  no production path used goes (AMEX self-check, Fortuneo legacy parsers, unused helpers).

- **Pull requests go green sooner.** CI runs only the jobs a pull request's changed paths can
  affect, a new push cancels the stale run, and the demo Playwright suite runs once instead of
  twice. Pushes to `main` and tags still run every job, and a new `ci-ok` check fails when a
  selected job did not pass. The app image builds its frontend and backend once, natively,
  instead of once per platform, and a new `APP_VERSION` build argument no longer reinstalls the
  dependencies (an edit to `frontend/package.json`, version field included, still does).
  Building `docker/Dockerfile` yourself now needs BuildKit (`docker buildx`).

### Fixed

- **Holding logos on the dashboard.** The dashboard's holdings list now shows a share's, fund's
  or coin's logo where it printed the first letters of the ticker, as the account pages already
  do. The ticker moves to the description line. Holdings without a logo and cash rows keep
  the ticker box.
- **Backend dependency baseline.** Restored Spring Boot 3.5.16 after a standalone Boot 4 parent
  bump left existing AOP and Testcontainers dependencies without managed versions. The coordinated
  Spring AI 2, Jackson 3, Spring Security 7, and test migration remains separate.
- **AMEX and Revolut browser base.** Restored Camoufox 0.4.11 to prevent Playwright
  dependency resolution and installer import failures while preserving the pinned browser
  and persistent-profile fingerprint behavior.
- **React Router v8 compatibility.** Use the DOM router provider's built-in
  `flushSync` integration, removing an adapter whose return type broke frontend
  compilation after the dependency upgrade.
  Resolved frontend documentation merge conflicts while preserving the v8 routing
  guidance and the DOM provider integration rationale.
- Release deployment verifies that a recreated bundled TLS proxy's active configuration uses
  `app-tls:8080`, reports legacy app targets or unreadable configuration before API readiness,
  and preserves unrelated upstreams. TLS Compose tests reserve unused subnets for custom
  addresses to avoid collisions on shared Docker hosts.

- **Revolut merge compatibility.** Nested challenge detection remains active alongside
  the shared sidecar authentication, health endpoint and sanitized logging.
- **Modern MCP protocol support is selectable.** Set `MCP_PROTOCOL=STREAMABLE` to serve protocol
  `2025-11-25` at `/mcp` for hosted connectors such as claude.ai, then recreate the app with
  `docker compose up -d --force-recreate app`: a plain `docker compose restart` keeps the old
  environment and the SSE default. Existing installations keep legacy SSE by default. Switching
  requires configuring other clients for Streamable HTTP. The existing Spring AI 1.1.8 supports
  this without a Boot 4 migration (#53).
- **CIC instance monitoring.** Admin status checks now cover all thirteen authentication
  sidecars, including CIC when a session exists. CIC's health response reports its shared
  base so an outdated image is detected alongside an unreachable sidecar.
- **Admin instance status with slow session counts.** Slow session-count queries no longer push
  the check past its 3 s deadline or mark reachable sidecars unreachable.
- **Toasts follow the selected theme.** Notifications use the app's light or dark palette
  even when it differs from the OS preference, and update when the theme changes (#327).

- **BoursoBank syncs a securities account whose lines sit in several sections.** The trading
  board can split an account's positions across more than one section of its summary. Only the
  longest list was read, so the lines of the others went missing and the whole sync stopped with
  `PORTFOLIO_INCOMPLETE`. All sections are now read when that is what makes the lines add up to
  the account's valuation (#361). The combined sections count identical holdings only once
  and reject conflicting duplicates, including a repeated broker symbol with an ISIN on only
  some rows (missing or malformed on the others), so repeated partial sections cannot hide
  missing holdings.
- **AI categorization works with Anthropic.** Every call to Claude failed with
  `400 max_tokens: Field required`, so no transaction was ever categorized with that
  provider. Picsou now sends the token limit the Anthropic API requires, with room for
  thinking and the answer. Categorization and the admin Test read the text answer after
  the model's thinking, including when thinking contains a summary, and Test reports a
  failure when the model returns no text answer.

- **Client addresses behind trusted proxies.** The bundled TLS proxy now preserves separate
  per-client login limits. nginx and Tomcat resolve forwarded addresses only from configured
  proxy peers, and rate limiters and audit logs use the same resolved address. Direct client
  headers do not replace the connection address. Public HTTP and HTTPS ports remain available
  to same-origin checks. Caddy's configurable static address stays outside the TLS bridge's
  automatic allocation range, allowing fresh startup and repeat deployment migrations
  alongside the running app without address conflicts. The release deployment script
  recreates a running bundled TLS proxy after the app cutover, applying the new network
  and upstream while preserving certificates, so upgrades also receive the fix. It waits up to
  60 seconds for proxy health before the API probe and fails clearly if recreation or health
  verification fails (Compose v2.17+ required). Stopped proxies remain stopped, even when the
  `tls` profile is enabled. Docker proxy tests handle daemon timeouts and retry subnets across
  private ranges; the live default-address case uses an unused subnet to avoid existing installs.
  **Upgrade note:** the app always joins the new `tls-proxy` bridge (`172.30.253.0/29`),
  including on non-TLS installs. If it overlaps an existing Docker network,
  `docker compose up -d` and `deploy.sh` fail with `networks have overlapping IPv4`.
  Before upgrading, set `PICSOU_PROXY_SUBNET`, `PICSOU_PROXY_IP`, and
  `PICSOU_PROXY_IP_RANGE` together in your existing `docker/.env` to non-conflicting values.
  See the [proxy network requirements](docs/features/docker-deployment.md#trusted-proxy-client-addresses).

- **Shared Camoufox images for AMEX and Revolut.** Both sidecars now inherit the
  same published browser base digest and common FastAPI/uvicorn pins. Revolut's
  ARM64 image downloads the ARM64 Firefox build instead of the x86_64 archive.
  Browser/Playwright versions and ports are preserved. Revolut pins its service
  UID to 999 so existing profile volumes stay readable and writable after upgrades.
  Their shared Xvfb startup clears stale locks and refuses to start
  without a ready display. The admin status check detects older Camoufox images.
  CI adds offline browser smoke checks on native ARM64;
  bank login compatibility remains unverified. The shared Python runtime guard
  remains in CI alongside the separate Camoufox tests. Dependabot now covers Maven,
  bun, shared pip requirements, all Dockerfile directories and Compose images weekly.

- **Caisse d'Epargne sync after Sécur'Pass approval.** If the login completion response is
  lost or returns 502 or 504, the approval card stays open while Picsou checks the session
  every three seconds for up to 180 seconds. An active session queues the first sync once.
  Status requests taking longer than three seconds are allowed to finish.
  If no session appears, the panel reports the approval timeout. Login requests are never
  replayed (#350).

- **A transaction no longer overwrites a valued account.** Adding, editing or deleting a
  transaction by hand on a SCPI, a property or an employee-savings plan, a dividend for
  instance, replaced its value with the sum of its transactions, and deleting the last one left
  it at zero. The transaction is still recorded, but the balance keeps its valuation. The
  HomeBank import now refuses these accounts, and a PER, as targets, like the Actual Budget
  import already did. Both importers and the manual ledger share one definition,
  `AccountType.isLedger()`.

- **Privacy mode and locale formatting.** The budget allocation donut now masks its centre total
  and uses the app locale for compact amounts. The money guard also rejects direct compact
  formatting. Transaction details show the weekday and long date in the app language and keep
  date-only values on their calendar day in every time zone. Admin activity timestamps follow
  the app locale, and allocation comparison keys no longer depend on the browser locale.

- **Enable Banking account balances and details.** Accounts in a shared balance list,
  such as Qonto business accounts, now select entries matching the account description
  before applying ISO balance-type priority. For Qonto or an unknown ASPSP, unmatched lists
  with distinct labels fail even when one balance type has higher priority. Missing or unmatched
  descriptions cannot use entries claimed by another session account. Shared descriptions
  cannot establish ownership for Qonto or unknown ASPSPs. Other accounts keep syncing. Generic-label
  fallback requires a single unclaimed entry or consistent unclaimed labels. Overlapping
  fallback labels are ambiguous for Qonto and unknown ASPSPs even when both responses have
  one label, so shared lists cannot assign the same preferred balance to several accounts.
  Other named ASPSPs retain account-scoped type ranking, including distinct balance-type labels,
  overlapping labels and independent zero balances, unless the response names a distinct sibling.
  Accounts at these banks can share their own description and still sync independently.
  Unique description matches still sync zero balances.
  Ownership never depends on amounts or changes between requests. Competing
  fallback accounts all fail safely. Unavailable sibling details prevent shared-description
  matches as well as fallback. Invalid sibling balance responses prevent shared fallback
  while preserving complete description claims. Skipping a soft-deleted account logs
  an IBAN fingerprint instead of the full IBAN.
  Flat account details supply the IBAN and the description, product, or holder name
  for new accounts, bounded to 100 characters after matching the full description.
  Ambiguous or missing balances fail explicitly
  instead of selecting another account's balance or storing zero. Existing account
  names stay unchanged and can be edited in the account form. Currency subaccounts sharing
  an IBAN remain separate, with balances and snapshots valued in the correct currency.
  IBAN matching and deletion guards include currency while retaining uid-rotation support.
  A deleted uid takes precedence over an active IBAN match, so deleting an old Enable Banking
  duplicate stops its balance and transaction imports without taking over another connector's row.
  Accounts found by uid reconcile previously misparsed currencies before saving balances
  and converting the current day's snapshot to EUR, so later syncs keep those accounts separate.
  Revolut discovery and sync use the same currency-aware match for these imported accounts.
  Deleting or voluntarily restoring one currency does not affect another sharing its IBAN.
  IBAN backfill respects deleted accounts, so reconnecting Revolut restores its original
  row without creating an ambiguous active match.
  Caisse d'Epargne loans link to the member's EUR account when currencies share an IBAN,
  keeping the import from failing on multiple matches. Revolut converts native balances to
  EUR before writing snapshots, keeping their value and invested amount in the same currency.
- **The demo no longer looks broken.** Every page now gets an answer from the demo build:
  holdings on every account, prices, connected apps, the status of each provider, the budget's
  transactions and the fourth goal no longer leave a card loading forever or a table empty. Its
  figures agree from page to page: the dashboard's net worth and portfolio performance match the
  Accounts total, an investment account is worth its holdings at the quotes shown and its
  performance over a range follows those quotes, the family view shows the same accounts, and the car loan and the house's
  mortgage are real accounts under French names. Performance and the 24-hour chart cover the
  accounts the dashboard selects, the 24-hour chart follows the hourly quotes, and the history
  ends on today's value instead of placing it on the first of the month. The budget's
  transaction list holds the same expenses as the spending breakdown for the month and the
  year to date, even on the first day of the month. Cashflow totals and every chart bucket
  sum those same dated rows, and the checking account lists the same transactions as global
  search. Categorizing a transaction updates the inbox, spending, category drill, envelopes,
  cashflow, and Sankey together, including direct parent assignments. Loan history follows
  each dated amortization installment. Goal calendars no longer change on every
  reload, and a goal's badge matches its calendar. Dates follow today, so the card's next debit
  and the goal deadlines are ahead of you, and the budget opens on the current month instead of
  the previous one in France. Settings shows the demo user's name, and opening `/admin` in a
  fresh demo tab waits for that user's role. SCPI edits update the dashboard, aggregate history,
  P&L and 24-hour chart during the same session (#277).
- **Enable Banking setup guidance.** Registration now lists the required application fields,
  explains email-link sign-in and account-linked activation, and describes restricted-mode
  limits. Key import is the default. Server key generation requires an explicit action.
  The success screen distinguishes application configuration from connecting bank accounts,
  and network failures show a translated Picsou connection message in all four languages.
- **Caisse d'Epargne loan insurance rounding.** Personal and home loans now
  retain the correct cent-rounded insurance at exact half-cent annuity boundaries
  and extremely small positive nominal rates. Directed Decimal bounds certify
  the rounded annuity, with an exact rational fallback when the bounds disagree.
  This prevents an extra cent of insurance from reducing the capital repaid in
  the amortization schedule.
- **Trade Republic crypto is valued at its market price again.** The connector guessed the
  venue of each price subscription (`TRD0` for crypto). Trade Republic refused that guess, and
  every crypto position was valued at its average buy-in, which hid its whole gain or loss
  from the net worth. The connector now asks Trade Republic which venue prices each
  instrument. When a price still does not come back, the holding shows no current price
  instead of its buy-in, and the sync log names it (#268).
- **Numbers and labels follow the interface language.** Percentages are formatted by the
  locale everywhere ("8,3 %" in French, "8.3%" in English) instead of a dot and a hand-placed
  sign. Every amount axis uses one compact format ("60 k €", "1,25 M €") instead of "60.0k",
  in a gutter wide enough for the widest negative tick, German "-250.000 €". The cashflow
  chart's axis and tooltip, and the allocation donut's tooltip, are now hidden in privacy mode
  like every other amount. French thousands separators are visible again
  in large amounts: the bundled font has no narrow no-break space, so "51 646,95 €" used to
  read as "51646,95 €". Holding quantities, the average buy-in, card reward points and the
  valuation sample size follow the interface language rather than the browser's.
  In French, English leftovers are translated ("/mo", "Browser",
  "Timeline", "YTD", "Exchanges", "Wallets", "pockets", the raw `LINKED` connection status),
  "1 autre objectif" takes the singular, labels take a space before the colon, and the
  settings and Revolut texts that said "tu" now say "vous". German and Spanish translate the
  auto-confirmed subscription badge, the AI suggestion and the savings rate labels. The
  profile form shows its amounts in the member's notation with their unit (#274).
- **Pages no longer jump while they load, and error pages keep the app around them.**
  A page that loads quickly now appears directly. A slower one shows a page title and
  one block in its place, not a dashboard-shaped placeholder that the real page then
  replaces. The 404, 403 and 500 pages appear inside the sidebar and navigation when
  you are signed in, including after a browser restart with "Remember Me". A server
  error inside that sidebar no longer reloads the error page in a loop. Each error page
  offers "Back to dashboard" and "Back". Session checks and opening the setup wizard
  show a centred spinner rather than a full-screen dashboard placeholder or an empty
  screen. Moving between setup steps keeps the wizard frame on screen; only the step
  area stays empty until the next step loads.
- **Demo budget dates are no longer one day early east of UTC.** In Paris the demo showed the
  current cycle as 30/09 to 30/10 on 31 October, opened the budget pages on September, and
  listed every upcoming recurring charge a day before its series' next date. The demo now
  writes local calendar dates, so the cycle is 01/10 to 31/10 and both recurring cards agree
  in every timezone (#280). The demo's upcoming-charges calendar also no longer skips a
  month after a charge due on the 31st: it moves to the last day of a shorter month, as the
  backend does.
- **The cashflow diagram labels every destination again.** With a dozen destinations the
  Sankey squeezed each node to a few pixels and hid all their labels; it now grows taller
  instead and shows each name with its amount. A card too narrow for those labels (a phone, or a
  small window with the sidebar open) lists the flows as bars instead of folding the diagram's
  columns over each other. The list under the flow is titled
  "Répartition du revenu", so "Sorties" only ever means spending. A transaction card with
  nothing to show (an account without transactions, a search with no match, an empty
  period on `/budget/transactions`) now says so instead of staying blank, the demo serves
  `/budget/transactions`, and the "Sans catégorie" row lines up with the rows above it.
- **The goal calendar shows every month without a hidden scroller.** The year grid now wraps
  (six months per row on a desktop, three on a phone) and opens on the current month, where it
  used to cut off at May or June and hide the recent months behind a horizontal scroll. The goal
  name is the page title, with "Calendrier" above it, instead of "Calendrier de Apport
  immobilier". Ring amounts and objectives are written in whole euros at 11px or larger, so a
  row no longer mixes "984,72 €" with "1 k €", and the objective reads 1 373 € like the header.
  A legend tells the share of the objective reached (94%) from the overshoot (+8%), and the
  overshoot arc is now drawn at the ring's width (#282).
- **Alignment and control consistency pass (budget, account detail, charts).** Chart Y axes
  are now wide enough for every tick they draw, so labels such as "10.00k", "-3.5k" and
  "-250k" are no longer clipped. The investment account chart is titled "Valeur et capital investi", the
  name of what it plots. A holding or dividend without a logo shows its name's initials
  instead of an empty grey circle, unless that name is only its ticker. A dividend with no
  payment date says "Date inconnue" and stays on one line. Income on an account's
  transactions carries its "+", and a zero amount carries no sign. Monthly
  statements line up with their title and read "1er octobre 2026". In Budget, "OK" in "Ce
  qui a changé" has a check mark rather than the undo arrow, and the dates and amounts of
  the recurring lists stay in fixed columns. Envelopes say "87,70 € restants · 82 %" or
  "37,90 € de dépassement", in German and Spanish too. Category pickers, rule buttons and
  filters share one 40px height, the transaction filters show dates in your date format,
  and screen readers announce the account and category filters by name. The confidence slider
  and the switches follow the dark theme, category names are no longer cut short on mobile,
  and the "À catégoriser" count sits next to its label.
  ([#283](https://github.com/Cloeille/picsou-finance/issues/283))
- **Every BoursoBank livret now syncs its transactions, not only the LEP.** A Livret A, LDDS,
  Livret Jeune, PEL, CEL or Livret Bourso+ used to sync its balance with no operations, so
  money moving in and out of it never reached Budget. The BoursoBank sync now reads the last
  90 days of operations and the IBAN of every current account and livret, through the same
  importer and duplicate checks as the current account. A livret whose history page cannot
  be read, or is too slow (the history reads only use what is left of a 60 s budget counted
  from the start of the accounts read, after balances and holdings), still syncs its balance. ([#167](https://github.com/Cloeille/picsou-finance/issues/167))
- **Caisse d'Epargne login no longer stalls on the identifier page.** Some instances of the
  bank's login page name the identifier field differently, so the sidecar waited 30 s for a
  field that never appeared and reported a changed data format before anything was typed.
  Both variants are now recognised.
- **Controls no longer spill out of their card on phones** (#273). At 360–390px the Settings
  theme and language switches (Spanish was hidden), the family sharing choices, the Analysis
  card toggles and the account Transactions buttons were cut at the card edge. Settings and
  sharing choices now stretch across the card, and card toggles move under the title. The
  Accounts filters and Sync providers sit on one row you can swipe instead of up to eight
  ragged rows; that row, like the Budget sections, fades at the edge that hides more, opens
  on the current section and brings a newly picked tab fully into view, without cutting the
  keyboard focus ring or undoing a swipe when a count loads late. Goal names and page titles wrap to a second line instead of being
  cut with an ellipsis.
- **Phone layout: page margins, the end of each page, and Family.** On a phone, pages ran 4 px
  from the screen edge while the bottom bar sat 16 px in, and the last card of every page
  touched the bar. Pages now keep the bar's 16 px margin on every side and end 16 px above it.
  Family, missing from the bottom bar, now has its own entry
  and is highlighted on its page. The FR/EN switch made room for it and left the bar; the
  language stays available in Settings, with all four languages.
- **First Trade Republic login after a fresh start.** On a cold `tr-auth` container the first
  login often failed with "please check your credentials" although the phone number and PIN
  were right: the headless browser had not yet received the AWS WAF token, so Trade Republic's
  firewall rejected the request. `tr-auth` now waits for the token and retries with a second
  browser before contacting Trade Republic, and still answers within the backend's 60 s wait.
  A firewall rejection now reads "Trade Republic blocked the request. Retry in a minute."
  A Trade Republic timeout or a broken browser no longer reads as a credentials error.
  (#266)
- **Primary blue and chart strokes are readable in dark mode.** The dark theme's primary blue
  was darker than the light one, so blue text, badges ("This device", AI category
  suggestions) and progress bars sat at about 2:1 on the dark cards, and the dashed "Capital
  invested" line kept its light-mode dark green. Dark mode now uses a lighter blue with navy
  labels on blue buttons that stay readable on hover, a lighter chart ramp, and a fainter
  net-worth area so the "Capital invested" line stands out where it crosses it; every primary
  text, badge and bar clears WCAG AA. Light mode is unchanged. The demo's Revolut accounts now use the indigo a real
  Revolut sync assigns (#275).
- **American Express no longer stores a second copy of a charge AMEX re-describes.** A
  charge that came back under a new label between two syncs (`ANTHROPIC PBC` then
  `ANTHROPIC* CLAUDE SUB   SAN FRANCISCO`) was inserted beside the stored one without its
  category, so budgets counted it twice. The stored row now takes the new label and keeps its
  category; two identical purchases on the same day stay two rows. A relabelled charge is
  matched only when it is the one purchase stored and the one reported for its date and amount,
  so no charge takes another's category or recurring series. Copies stored before the
  fix are not removed automatically, since nothing tells them from a genuine second purchase;
  delete them by hand (#245).
- **BoursoBank sync no longer fails when the dashboard lists children's accounts.** A holder
  who manages a minor's accounts gets a "Comptes de mes enfants" panel, which the connector
  did not know: its cards failed the completeness check and the whole sync stopped with
  `UPSTREAM_FORMAT_CHANGED`, the holder's own PEA included. These accounts are now skipped,
  like loans and insurance, since they belong to the child.
- **BoursoBank no longer merges two funds that resolve to the same ticker.** When two lines
  of a PEA or compte-titres with different ISINs got the same ticker (two share classes of
  one fund, for example), they became one holding recorded under only one of the ISINs, so
  fund facts and composition described the wrong fund for part of it. The sync now stops
  with `INVALID_DATA` and keeps the last good portfolio. Lines with the same ISIN still
  merge ([#302](https://github.com/Cloeille/picsou-finance/issues/302)).
- **Upgrading a 1.0.11–1.0.18 database to 1.1.0.** The backend no longer stops at boot with 13
  Flyway checksum mismatches (V38, V51, V54–V64). Merging main into 1.1.0 had moved these
  migrations to new versions, and edited comments in five of them. Before Flyway validates, the
  backend now moves each of those history rows to its new version, so nothing re-runs, and then
  applies the 1.1.0 migrations the database never ran
- **Upgrading a 1.0.6–1.0.18 database to 1.1.0.** The backend no longer stops at boot with
  Flyway checksum mismatches (V33 on 1.0.6; V38, V51, V54–V64 on 1.0.11–1.0.18). Merging main
  into 1.1.0 had moved these migrations to new versions, and edited comments in five of them;
  1.0.6 had applied today's V36 as V33. Before Flyway validates, the backend now moves each of
  those history rows to its new version, so nothing re-runs, and then applies the 1.1.0
  migrations the database never ran
  ([#265](https://github.com/Cloeille/picsou-finance/issues/265)). Before upgrading, run the
  duplicate-account check in the
  [upgrade note](docs/features/docker-deployment.md#upgrading-a-10x-database-to-110): these
  databases now run V47, which deletes active accounts sharing an external id and member, so the
  backend refuses to migrate while such duplicates exist, including one synced in while the
  upgrade runs. Do not run `flyway repair`, and keep
  Flyway enabled.
- **Sidebar style prompt shows what each style looks like.** The two miniatures in the
  first-launch "choose your sidebar style" window now match the real sidebars: logo on the left
  beside the privacy toggle, two-line nav items, a full-height column with the member row and
  settings gear at the bottom for the current style, and a shorter card ending on the member row,
  with Settings among the items, for the classic one. The classic sidebar also stopped cutting
  long nav subtitles ("Répartition & diversification"); they now wrap to a second line.

- **Account edit and delete buttons on touch screens.** On the Accounts page these buttons
  only appeared on mouse hover, so a phone or tablet never showed them (while a blind tap in
  the card's corner could still hit delete). They now stay visible on touch screens and when
  keyboard focus is inside the card.
- **Hidden accounts no longer count in the budget.** Hiding an account already took it out of
  the dashboard and allocation views, but its transactions still fed spending, cashflow,
  envelopes and recurring detection. When the same bank account is synced by two connectors
  and one copy is hidden, every movement was counted twice. Opening the hidden account itself
  still lists its transactions.
- **MCP calls no longer time out after a few idle minutes.** The MCP SSE stream stayed silent
  between two replies, so clients dropped it as idle (Claude Code after about 6 minutes, the
  Python MCP SDK after 300 s) and the next call timed out. The server now pings every open
  session every 60 s (`MCP_KEEP_ALIVE_INTERVAL`). This moves the backend to Spring AI 1.1.8 and
  Spring Boot 3.5.16; the transport stays HTTP+SSE on `/mcp`. See
  [ADR](docs/decisions/2026-10-27-spring-ai-1-1-for-mcp-sse-keep-alive.md).
- **Add account and Sync all now list every sidecar connector.** American Express, CORUM and
  Sofidy were missing from both windows. An expired CORUM or Sofidy session stays listed in
  Sync all with a reconnect button while you still hold one of their SCPI accounts, instead
  of disappearing.
- **Revolut stops the approval wait when a captcha blocks login.** A visible challenge now takes
  precedence over passcode fields and is checked again after passcode entry and during approval.
  The sidecar returns `HUMAN_VERIFICATION_REQUIRED` and clears the countdown when a challenge
  appears later. The error text reports the blocked sign-in without claiming whether a push was
  sent. An unknown post-phone page or a login step that times out returns
  `UPSTREAM_FORMAT_CHANGED`. Human challenge completion remains unavailable. See
  [feature note](docs/features/revolut-sidecar.md).
- **Revolut recognizes nested hCaptcha challenges and ignores parked frames.** Challenge checks
  follow the browser's frame tree and require visible space through every parent frame. Transparent,
  offscreen, clipped, and one-pixel frames no longer block sign-in. Only hCaptcha hosts count.
  Overflow clipping follows CSS containing blocks and transformed padding boxes, so visible positioned
  challenges are detected and borders around empty wrappers do not trigger a false challenge.
  A frame can restore visibility inside a hidden ancestor. Only visible iframe content counts,
  excluding its own border and padding after transforms.
  A detected challenge keeps the existing `HUMAN_VERIFICATION_REQUIRED` error. Manual challenge
  completion remains unavailable.
  The shared Camoufox image includes the detector alongside the login module and keeps
  the shared Xvfb entrypoint and Revolut runtime settings.
- **BoursoBank account names show apostrophes and ampersands as typed.** A name such as
  `LIVRET D'EPARGNE` was stored as `LIVRET D&#039;EPARGNE` and shown that way in the
  dashboard, legend and accounts list. The next BoursoBank sync rewrites existing names.
- **Long account names stay inside their tile in the Allocation treemap.** They end with an
  ellipsis instead of spilling over neighbouring tiles; hovering the tile shows the full name.
- **An investment account's detail page shows its positions once.** The Positions card and the
  realized gains on closed positions were each rendered twice, one under the other, on any
  account with holdings (PEA, CTO, PER, crypto…). Values were right; only the display repeated.
- **HomeBank iOS imports retain the opening amount when mapped to an existing manual account.**
  The non-zero opening is added once as a stable transfer ledger row before rebuilding
  the balance and snapshots. Repeat imports do not duplicate it; synced balances stay untouched.
- **Revolut pockets/vaults and Bourso current-account/LEP activity feed Budget.**
  Real Revolut pockets use their internal pocket ID for the bounded 90-day
  harvest, without changing persisted vault IDs. Bourso reads booked movements
  and reuses the shared sidecar importer, preserving legacy IDs and categories
  during strict overlap matching. Only verified mirrored Revolut legs are
  classified as internal transfers; a generic virement label alone is not.
  ([#213](https://github.com/Cloeille/picsou-finance/issues/213))
- **The budget money-flow chart no longer calls unspent money "savings".** Income left on the
  current account is now shown as "Unspent", and spending above income as "Taken from balance".
  Only money actually transferred to a savings or investment account appears as savings, with one
  band per account labelled "Savings · Livret A" or "Investment · PEA", taken out of the unspent
  part. Savings are counted net per account, so money moved out and back is not savings;
  withdrawals from a savings account and transfers to or from accounts not linked in Picsou are
  shown as such. Trade Republic purchases and sales with matching cash and investment legs are
  counted once, without a fictitious incoming or outgoing transfer.

- **AMEX and DEGIRO deployments can use CI-built images instead of local builds.**
  Both authentication sidecars are included in GHCR publishing and image-based
  CI tests, and the deployment Compose file offers the same image/build choice
  as the other providers. AMEX selects the pinned browser archive for AMD64 or ARM64.
  New packages require public visibility before anonymous pulls.

- **AMEX login works again after AMEX changed the page where you choose SMS or e-mail for the security code.**
  The page now lists your masked phone number and e-mail address as radio choices instead of
  buttons, so Picsou could not pick one and the login failed with an upstream format error. It
  now selects the channel you asked for and continues to the code entry.

- **An AMEX card no longer shows a statement you already paid by direct debit as debt.**
  The card used to count the paid statement again on top of your new purchases. It now shows
  only what is still owed on the statement plus the purchases made since. A refund or an
  overpayment larger than the statement now shows as a credit on the card.

- **Dashboard "Sync all" stays in place, including remembered Revolut sessions.** Revolut
  discovery is auto-confirmed with remembered credentials preserved and deleted accounts
  excluded. A discovery that completes or fails before the start response arrives no longer
  leaves the row spinning forever; errors refresh session status and reauthentication routing.
  Navigating away from the dashboard before discovery finishes still drops client-side confirm
  ([#207](https://github.com/Cloeille/picsou-finance/issues/207)).

- **MCP sync no longer hides an expired browser session or loses the status report after a database error.**
  BoursoBank, Bourse Direct, Amundi and Fortuneo distinguish an inactive session requiring a new login
  from another recorded failure and from no connection. Exceptions retain server-side diagnostics
  without exposing database details. Status reads isolate each reader's transaction, and every
  sync trigger explains that its cooldown is shared with the other trigger tools.

- **A credit card on the dashboard's liabilities card no longer shows `NaN% · NaN €/mo`.**
  The API leaves out empty fields, and the card mistook a missing repayment percentage for a
  configured loan. A loan without parameters still shows the "Parameters not configured"
  hint. A credit card now shows its amount due and payment date when its provider reports
  them, and nothing extra otherwise. An AI call without token usage shows a dash again in
  the AI activity table.
  ([#197](https://github.com/Cloeille/picsou-finance/issues/197))
- **Deleting an account through the MCP assistant now also disconnects the bank, wallet or broker when it was the last account on that connection, and says which one.** ([#176](https://github.com/Cloeille/picsou-finance/issues/176))
- **A BoursoBank access with a personal and a business identity now syncs the personal one.** BoursoBank shows such an access an identity selector before the dashboard, which the connector used to report as a site format change. It now switches to the personal identity on each sync, and says so plainly when it cannot tell which identity is personal. Business identities are not synced. ([#153](https://github.com/Cloeille/picsou-finance/issues/153))
- **Amounts like `12.500,50` or `1.000.000` are saved in full.** Amount fields dropped every
  separator after the first one, so `12.500,50` (German or Spanish) or `12,500.50` (English)
  was saved as 12.5005 and `1.000.000` as 1. Thousands are now read when the digits are
  grouped by three. A single separator is still the decimal one, so `12,50` gives 12.5 and
  `1.000` on its own still gives 1.
- **A 1.1.0 database that applied migrations before they were renumbered starts again.**
  The old V80, V81 and V86–V88 rows are moved to V93–V99 before Flyway validates, matched on
  version, description and checksum, so the boot no longer fails and those migrations do not run
  twice. **If you set `SPRING_FLYWAY_ENABLED=false` to work around it, remove it after upgrading**:
  with Flyway off, newer migrations such as V103 never run and the application refuses to start.
  See the upgrade note in `docs/features/docker-deployment.md`.
  ([#174](https://github.com/Cloeille/picsou-finance/issues/174))

### Security

- **Sidecars share one dependency pin set.** Bourse Direct, Fortuneo, Trade Republic and
  DEGIRO move from fastapi 0.111 (and the Starlette range with published DoS advisories it
  pulled in) to fastapi 0.141, uvicorn 0.52 and pydantic 2.13, DEGIRO and Trade Republic
  from httpx 0.27 to 0.28, and Trade Republic from Playwright 1.44 to 1.52. These four no
  longer get uvicorn's `[standard]` extras (uvloop, httptools, websockets) that fastapi 0.111
  pulled in: they run on the default asyncio loop and h11, like the other sidecars already did. A future
  bump is one line in `services/base/requirements*.txt` for all nine sidecars.

- **Every connector sidecar now checks the shared `APP_SIDECAR_API_KEY`.** The
  Trade Republic, Revolut, BoursoBank, Bourse Direct, Amundi, Fortuneo and DEGIRO
  sidecars carry bank logins and one-time codes, yet any container on the Compose
  network could drive them. They now refuse to start without the key and answer
  every route except `/health` with a 401 unless the backend presents it, as
  CORUM and Sofidy already did. The Fortuneo and Revolut adapters now send it
  too. **Upgrade note:** both Compose files forward the key to every sidecar they define, so
  a `docker/.env` that already sets it needs no change; recreate the app and all
  sidecars together. ([#169](https://github.com/Cloeille/picsou-finance/issues/169))
- **Another site can no longer act on your Picsou account through your browser.** The login
  cookies are `SameSite=Lax`, which still lets a page on a sibling subdomain (another app on
  the same home domain) submit forms to Picsou with your session, and several actions accept
  such a form. The API now rejects a cookie-authenticated change (`POST`, `PUT`, `PATCH`,
  `DELETE`) sent from another origin, using the browser's `Sec-Fetch-Site` header, or
  `Origin`/`Referer` when it is missing. Origins on the CORS allow-list, the iOS app and MCP
  clients are unaffected. The bank connection callback now completes with a `POST` instead
  of a `GET`.
- **A crafted value can no longer forge lines in the backend log.** A search term, a ticker,
  an uploaded file name or CSV line, or an error page from a price provider could carry line
  breaks or terminal escape codes into the log, and so fake an entry or garble the terminal.
  The backend log now replaces line breaks and control characters with `?` in every message
  and in exception messages, and the values an outsider controls are also cleaned where they
  are logged. The log layout is unchanged; the backend logs to the console only, as before.
  The Trade Republic, DEGIRO and Revolut sidecars escape line breaks and control characters
  in each log record too, so a multi-line browser error or traceback now prints on one line
  with `\n` markers.
- **The Trade Republic and DEGIRO sidecars only put well-formed values in their upstream
  URLs.** The Trade Republic process id and code, and the DEGIRO account number and session
  id, were pasted into the request path as received, so a crafted value could point the
  sidecar at another path on the broker's API. They are now checked against their real
  shape first and refused otherwise.
- **The Trade Republic sidecar log shows only the last two digits of your phone number.** It
  kept the first three characters too, which for a number typed without `+33` or a leading
  `0` was five of its nine digits.
- **CI and image builds run fixed versions of their GitHub Actions.** Every third-party action
  is pinned to a commit instead of a movable tag, so a retagged or compromised action can no
  longer run in the job that pushes the Docker images. Dependabot proposes the updates weekly.


## [1.1.0] — 2026-10-30

Minor release: a complete **Budget & Cashflow** module — zero-config and "Apple-like". Fed by
Enable Banking transaction sync with a full manual fallback (it works with no synced bank at all),
it categorizes every transaction automatically by *brand* against an embedded, offline knowledge
base — before the user tags a single thing — and presents spending through a clean nested-route
information architecture.

### Added

- **Zero-config brand categorization.** An embedded, **offline** merchant knowledge base (137
  common FR/EU brands) categorizes synced transactions automatically, from the very first sync,
  with no setup and no ML or external service. It slots in as a pure fallback behind the existing
  rule engine, so the precedence **manual choice > learned rule > brand KB > uncategorized** is
  never inverted and no per-member rows are written. A KB version bump (`kb_version`) re-categorizes
  in place without ever overriding a user's choice.
- **Clean merchant names everywhere.** A pure `MerchantNormalizer` strips payment-processor wrappers
  (`PAYPAL *…`, `SUMUP *…`), card/reference digits, and date noise into a canonical `merchant_label`,
  stamped on every transaction whether or not it ends up categorized.
- **Merchant avatars.** `MerchantAvatar` renders an initial-monogram with a deterministic, offline
  colour in every transaction list — no network by default.
- **Cashflow flow diagram.** Income sources → a central hub → spending categories, drawn as a
  **Sankey diagram** on ≥ `md` viewports and as compact **Flow Bars** on phones, internal transfers
  excluded. A per-category **drill** lists the transactions (and, for a parent, a per-child rollup).
- **Sub-categories.** Categories now form a one-level **tree** (`parent_id` + a stable `slug`).
  Aggregation stays leaf-only so a euro is never counted under both a parent and a child; a parent
  envelope rolls up its whole subtree, guarded against parent/child double-budgeting.
- **Recurring v2 with silent auto-confirm.** Detection keys on the canonical merchant identity (not
  the drifting raw counterparty), scores a confidence, and **silently auto-confirms** high-confidence
  series (≥ 3 regular occurrences, fixed amount, confidence ≥ 0.80). The safety net: a **price-change
  alert**, an **activity feed** of "what changed", and **per-item undo** — silent is never
  unexplained. `transaction.recurring_series_id` is now populated, linking each charge to its series.
- **New information architecture (`/budget/*`).** The single tabbed page became a `BudgetLayout` with
  nested routes — Overview, Spending (+ drill), Subscriptions, Envelopes, Settings — a segmented
  sub-nav on desktop and a bottom bar on mobile. **Review is contextual**: a banner on the Overview
  when there are items to correct, not a permanent tab.
- **Opt-in brand logos.** Off by default. When enabled, a server-side proxy
  (`GET /api/merchants/{id}/logo`) fetches logos from DuckDuckGo's keyless icon service behind a
  port/adapter, with an in-memory TTL cache, a per-IP rate limit, and a per-member gate; the
  monogram is always the fallback, and logos never feed categorization.
- **Fortuneo sync.** A Playwright sidecar handles login and the security code,
  then imports PEA, PEA-PME, CTO and current accounts with their balances,
  cash, positions and transactions. Portfolio imports are reconciled and fail
  closed rather than replacing valid data with a partial snapshot. See
  [feature notes](docs/features/fortuneo.md).
- **The French regulated passbooks each get their own account type.** Livret A,
  LDDS, Livret Jeune, PEL and CEL sit alongside the existing LEP instead of all
  collapsing into the generic "Livret d'épargne", so a household holding several
  can tell them apart on the Accounts page — they still total together under the
  Savings filter. The BoursoBank sidecar recognises each of them from the label
  the bank prints, so synced livrets arrive typed rather than lumped; a bank's
  own house passbook (Livret Bourso+) stays the generic type, since it is not a
  regulated product. A new check runs every `AccountType` against the real
  PostgreSQL enum, so a type added without its migration can no longer pass a
  green build and fail on first save.
- **Manual accounts can show their bank's logo.** The bank field of the
  hand-entered account form now searches the institution catalog as you type:
  pick your bank and its real logo lands on the account card, the same one a
  connected account gets. The account still stores only the bank's name — the
  server re-resolves the logo itself from the institution's id, so no
  client-supplied image URL is ever persisted or fetched by a family member's
  browser. Loans get it too, from their lender. The field stays free text
  throughout: a bank the catalog doesn't list, or an Enable Banking install
  that was never configured, simply means no suggestions and the color circle it
  showed before. See [feature notes](docs/features/bank-logos.md).
- **BoursoBank sync — current accounts, livrets and, above all, the PEA.**
  Enable Banking cannot reach a securities account (PSD2 covers payment accounts
  only), so the envelope that often holds the largest balance was invisible.
  Picsou now signs in to BoursoBank directly and imports the current accounts,
  the livrets and the PEA/CTO with their cash, their total and every open
  position. A browserless Python sidecar handles the login: BoursoBank hands out
  its one anti-bot token in the page itself, so no Chromium is needed. The
  virtual keyboard — whose digits are images rather than text, on purpose — is
  decoded by matching each button's SVG. Only app validation is supported as a
  second factor; an SMS prompt is reported as such rather than as a wrong
  password, since every failed attempt counts toward a lockout. Credentials are
  never persisted, only the encrypted session. A portfolio whose total does not
  reconcile with its lines is refused wholesale and the last valid data kept.
  Accounts BoursoBank aggregates from *other* banks are deliberately left out —
  they would duplicate an Enable Banking connection. Reachable from the Sync
  page, the Add-account modal and the setup wizard, in all four locales, and its
  accounts carry the BoursoBank mark rather than a color circle. Validated
  end-to-end against a live account, PEA included.
  See [feature notes](docs/features/bourso-bank.md) and the
  [ADR](docs/decisions/2026-08-11-boursobank-httpx-sidecar.md).
- **Amundi Épargne Salariale sync.** Connect an Amundi account and import every
  funded employee savings plan — PEE/PEG, PERCO, PER Collectif — as its own
  account, leaving emptied and closed dispositifs out,
  with each FCPE line's units, unit value, valuation and unrealized gain. A
  dedicated read-only Playwright sidecar handles the captcha-gated login and the
  mandatory second factor, either an approval in the "Mon Épargne" app or an SMS
  code; credentials and codes are never persisted, only the encrypted session.
  Valuations come from Amundi rather than a price feed, since no FCPE is quotable
  on Yahoo. Imports expose queued/running/success/failure progress, reject plans
  whose total does not reconcile with their lines, and preserve the last valid
  holdings on failure. Reachable from the Sync page and the Add-account modal, in
  all four locales, and its accounts carry the Amundi logo rather than a color
  circle. See [feature notes](docs/features/amundi-epargne-salariale.md)
  and the [ADR](docs/decisions/2026-08-09-amundi-epargne-salariale-sidecar.md).
- **Meria crypto exchange sync.** Connect a Meria account with the single
  read-only API key from `dashboard.meria.com/account/api` — no API secret, and
  the add-exchange form now hides that field for exchanges that don't use one
  (`CryptoExchangePort.requiresApiSecret()`, enforced server-side in all four
  locales). Picsou sums spot wallets, staking and lending contracts per coin,
  counting a contract as its held amount — Meria's `reward` is cumulative
  interest already reflected there — then
  values the total in EUR through the existing price path; coins were added
  to the CoinGecko ticker map so Meria balances aren't silently unvalued. A
  failed sub-call fails the whole sync rather than writing a shrunken balance
  into the net-worth history. The account page groups its positions by product —
  Spot / Staking / Lending — and shows principal, accrued interest and total for
  each yield-bearing line. See [feature notes](docs/features/crypto-tracking.md).
- **Automatic real-estate valuation from open data.** Properties now describe themselves
  (type, category, geocoded address, living and land area, rooms, construction year, floor
  and lift, garage/parking, garden/terrace/balcony, energy rating, and acquisition costs)
  and are re-valued monthly from **free, unauthenticated, Licence Ouverte 2.0** sources:
  DGFiP transaction data via the Cerema DV3F indicators, address geocoding via the IGN
  Géoplateforme, and re-indexing on the INSEE housing price index. No API key and no
  subscription — the estimate writes the account balance, so net worth and the gain curve
  follow automatically, and a MANUAL mode freezes a user's own figure. Every heuristic
  applied to the commune median is disclosed in the UI, along with the confidence band,
  sample size and data vintage. Alsace-Moselle and Mayotte are explicitly reported as
  uncovered rather than given a plausible-looking wrong number. See
  [feature notes](docs/features/real-estate-valuation.md) and the
  [ADR](docs/decisions/2026-08-01-open-data-property-valuation.md).
- **Ownership shares on properties and loans.** A house or a mortgage can be split between
  family members; each member's net worth, history and goals count only their share, and the
  family view stops double-counting a jointly-owned property. A split may total under 100%,
  with the remainder reported as held outside Picsou. Reading a co-owned account is allowed,
  editing it stays with the owner. See
  [feature notes](docs/features/account-ownership-shares.md) and the
  [ADR](docs/decisions/2026-08-01-account-ownership-shares.md).
- **A guided "Immobilier" flow for adding a property.** A dedicated entry in "Ajouter un
  compte" replaces hunting for your house under "Manuel", and with the Immobilier filter
  active the page's primary button targets it directly. Three steps — what it is, where it is,
  what it cost — then the account, its description and its first estimate are created in one
  pass. Bathroom count is now recorded too, and feeds a small declared heuristic.
- **Mortgage-to-property linking.** A loan can be attached to the property it finances,
  giving gross property value, outstanding debt and net equity, both per property and across
  the portfolio.
- **Bourse Direct brokerage sync.** A dedicated read-only Playwright sidecar
  handles login and the six-digit security code, then imports PEA/CTO positions,
  average cost, current price, valuation and account cash. Credentials and OTPs
  are never persisted; only the complete browser session is encrypted at rest.
  Sessions support manual and daily sync, and accounts remain explicitly typed
  as PEA or securities accounts. Imports expose queued/running/success/failure
  progress, reject unreconciled partial portfolios, preserve the last valid
  holdings on failure, and retain native quote currencies alongside broker EUR
  valuations. See [feature notes](docs/features/bourse-direct.md) and the
  [ADR](docs/decisions/2026-07-21-bourse-direct-isolated-atomic-sync.md).
- **Interactive Brokers (IBKR) sync via the Flex Web Service.** Connect once with a
  read-only Flex token + an "Open Positions" query id; Picsou pulls open positions
  end-of-day and maps them to accounts + holdings (one account per IBKR account id),
  valued live in EUR through the existing ticker/price path. Cost basis is converted
  to the account base currency via `fxRateToBase`; per-tax-lot rows are de-duplicated.
  Daily auto-sync runs alongside the other connectors. A connection tab on the Sync
  page (paste token + query id, then sync/disconnect) drives it, in all four locales. See
  [ADR](docs/decisions/2026-07-19-ibkr-flex-web-service.md) and
  [feature note](docs/features/ibkr-sync.md).
### Fixed

- **Docker deployments with a custom PostgreSQL password no longer crash-loop because Spring uses `picsou`.**
  The entrypoint now forwards the resolved PostgreSQL password to Spring, while
  preserving an explicit Spring datasource password override. The database's
  own password must still be configured to match.
- **A Trade Republic position that never gets a price no longer fails the whole
  sync.** The read waited for every ticker subscription to answer, bounded only by
  a timeout on the gap between two frames, and answered tickers keep streaming
  deltas: with one silent subscription (a delisted share, a contingent value
  right) the gap never opened, the 45-second hard timeout failed the sync and no
  account was stored, right after a successful login. The read now stops after 30
  seconds in total and persists what answered; the silent position falls back to
  its average buy-in price, as a missing ticker price already did. A WebSocket
  error mid-read still keeps what arrived instead of failing the sync.
- **A BoursoBank contract invested in a single fund syncs instead of failing the
  whole import** ([#154](https://github.com/Cloeille/picsou-finance/issues/154)).
  Its trading summary reports the contract balance and one `fund` node, with no
  cash, valuation, total or positions list, so the sidecar refused it and every
  other BoursoBank account went unsynced with it. The contract is now read as
  fully invested: its balance is the account total and the fund's value, with a
  zero cash balance. A payload mixing both shapes, or carrying zero or several
  funds, is still refused.
- **A BoursoBank position whose gain is reported in a foreign currency is refused
  instead of being recorded as EUR.** The sidecar already refused a line valued in
  USD and dropped a USD cost basis, but read `gainLoss` as EUR whatever its
  currency. The backend derives a line's cost basis as value minus gain (first
  choice for the displayed P&L, fallback for the invested amount when
  `buyingPrice` is missing), so a 150 USD gain read as 150 EUR misstated it by
  the exchange-rate difference. The sync now fails with `INVALID_DATA` and keeps the last good
  portfolio; a gain without a currency is still read as EUR.
- **A price the provider could not deliver a minute ago no longer blanks a position
  in the exchange sync.** `refreshPrices` returned a remembered miss as a `null`
  price, `refreshCryptoQuotes` wrapped it in a quote, and the last-known-price
  fallback that exists for exactly this case was skipped: during a CoinGecko rate
  limit, an exchange account holding BTC and ETH was stored, and snapshotted for
  the day, at its BTC value alone. A remembered miss now stays out of the result,
  so the fallback runs, and misses expire after 60 seconds as documented rather
  than after the 15-minute hit TTL.
- **The startup price backfill no longer records a listed company's history under
  a coin's symbol.** Holdings of CRYPTO accounts are backfilled through CoinGecko
  only, as the hourly refresh already did; a coin CoinGecko cannot map is left
  without history instead of receiving twelve months of the stock trading under
  the same ticker (STX: Stacks in the wallet, Seagate on Nasdaq).
- **A cash account in USD, GBP or any other currency is worth its FX-converted
  balance again.** `toEur` used the currency code as a Yahoo chart symbol when the
  account had no ticker, and Yahoo answers `chart/USD` with the ProShares Ultra
  Semiconductors ETF (~89 USD a share): a 1 000 USD checking account showed as
  ~76 000 EUR on the dashboard and in every daily snapshot. Cash now converts with
  the `{CURRENCY}EUR=X` rate, and its cost basis is that same converted figure, so
  a foreign-currency account no longer reports the FX rate as a gain or a loss.
  The balances typed on the account form or as a manual snapshot, and the ones
  Enable Banking reports, are converted the same way before they enter the
  history, which always read them as EUR. A failed FX lookup is remembered for a
  minute instead of being retried by every valuation.
- **A CSV transaction import can no longer run twice on one preview.** The
  `fileToken` was removed from the cache only after the rows had been saved, so a
  second execute that arrived during the import (a double click, a request the
  client retried after a timeout) passed every check and saved the whole file a
  second time: duplicated transactions, and a cost basis and realized P&L off by
  exactly one import, with nothing to flag it. The token is now consumed atomically
  before anything is written, and handed back if the import fails, since its
  transaction rolled back.
- **Trade Republic re-authentication persists again.** Trade Republic now issues a
  session token longer than 1472 bytes, which `CryptoEncryption` inflates past the
  `VARCHAR(2000)` of `trade_republic_session.session_token`: the 2FA succeeded, then
  the INSERT that stored the session was refused, and every following sync asked to
  reconnect, forever. The three encrypted columns whose length a third party controls
  (the Trade Republic session and refresh tokens, the DEGIRO session blob) are now
  `TEXT`, as the Amundi, Bourse Direct and BoursoBank session state already was. (#115)
- **The 24H chart no longer leaves out the cash pocket of an investment account.**
  The hourly points valued a PEA or a compte-titres from its positions alone, so
  switching from a daily range to 24H made the total drop by the cash held in the
  envelope, a drop that never happened. The cash pocket now counts in the hourly
  value and in the invested amount, as the daily chart's today point already did,
  so the gain is unchanged and the two charts agree.
- **The 24H chart costs a Finary line the way the daily chart does.** A security Finary
  reports with a value and a gain but no buying value has no average buy-in, and the
  hourly points charged it nothing, so its whole value read as a gain. They now take the
  provider's cost (value minus gain) first, as the daily valuation already did. A line
  with neither a buying value nor a gain takes the daily chart's neutral baseline, the
  account balance, instead of counting as free units. The average buy-in is read as the
  EUR figure it is stored as: a Finary wallet put back in USD no longer converts it a
  second time, which turned an 80 EUR cost into 72 EUR and an 8 EUR gain nobody made.
- **A crypto token is never priced as the stock that shares its symbol.** The crypto-only
  price lookups asked the combined price provider whether it supported a symbol, and
  that provider accepts any stock symbol, so a token CoinGecko does not map reached
  Yahoo Finance. A Finary wallet holding 10 REG (RealToken, worth 10 EUR) was valued at
  Regency Centers' share price, 600 EUR, and the daily snapshot recorded it. Crypto
  lookups, the hourly crypto refresh, the crypto history backfill and the 24H chart's
  hourly series now stop at CoinGecko, and an unmapped token keeps the value its
  connector reported. The account page and the portfolio no longer replace that value
  with a generic live quote either: a crypto account keeps the backend's crypto-only
  valuation, while a stock sharing the symbol in another account still refreshes live.
- **Trade Republic and DEGIRO daily snapshots now cost today's positions, not
  yesterday's.** Both syncs took the day's snapshot before replacing the holdings,
  and the snapshot derives its invested amount from the holdings in the table, so
  every daily point carried the cost basis of the previous sync. The snapshot now
  follows the holdings. The Trade Republic PEA's cash pocket also reaches
  `cashBalance`, so it counts on both sides of the valuation instead of dropping
  out of the live value.
- **A refresh token now identifies its account by id, not by username.**
  `/api/auth/refresh` looked the account up by the username stored in the token's
  `sub` claim. A username can be changed, or freed and given to a new member, so
  a refresh token minted for one person could log its holder into whoever carried
  that name next, and a renamed user was logged out at the next refresh. The
  endpoint now resolves the immutable `uid` claim, as the access-token filter
  already did.
- **A goal month with an objective override shows what was actually saved.** The
  override was displayed as the amount saved and the computed objective stayed, so
  lowering December's target to 200 read as "200 of 500" whatever went in that
  month. The override now adjusts the objective, and the amount saved is the
  manual contribution or the balance delta.
- **A goal's average monthly contribution adds up its accounts.** It was a
  per-account mean compared with the goal-level monthly need, so three accounts
  saving 100 each reported a 100 contribution and a shortfall.
- **A loan whose monthly payment is computed now amortises its capital in full.**
  The computed annuity excluded the insurance, then the schedule subtracted the
  insurance from it, so every installment repaid less capital than the payment
  implied and the last one absorbed the difference.
- **A loan saved without dates is valued at the balance you entered**, not at the
  full borrowed amount. With no start and end date the schedule is empty and the
  "remaining balance" was the whole principal, on the dashboard and in the real
  estate equity.
- **A Bitcoin wallet whose xpub scan fails no longer shows a balance of zero.** Any
  error during the scan (an Esplora rate limit or outage, a timeout, an invalid
  key) was turned into 0 BTC and written into the account and its daily snapshot.
  The sync now fails and keeps the previous figures.
- **A coin sold or withdrawn from an exchange disappears from the account.** The
  exchange sync only ever added or updated holdings, so a sold coin kept its last
  price in the account's value and cost basis until the exchange was removed.
- **The Finary auto-sync runs in one transaction.** It called the import past the
  Spring proxy, so nothing was transactional on that path and a failure halfway
  left a half-imported account behind.
- **Mapping a Finary account onto a bank or broker account no longer steals that
  account from its connector.** The Finary id replaced the connector's external
  id, and the connector then created a duplicate at its next sync.
- **A Finary spreadsheet import no longer maps a row onto an account with a longer
  name.** The preview looked accounts up with an id that carried the category twice, so
  a `Savings` row named "Emergency" was matched to the account imported earlier as
  "Savings Emergency". Accepting the suggestion replaced that account's balance and its
  synced transactions. The preview now looks up the id the import stores.
- **A rebuilt Finary or manual-cash history dates each balance at the end of its
  day.** The rebuilt snapshot for a day held the balance before that day's
  transactions, so every point of the rebuilt history was one day off.
- **A Finary position without a quantity no longer deletes the account's holdings.**
  The import skipped the line, then replaced the holdings with what was left, so one
  share Finary sent with `quantity: null` vanished with its cost basis. Such a payload
  now keeps the account's holdings and cash as they were; an explicit zero still
  closes the position.
- **BoursoBank's fraud-education interstitial no longer reads as a wrong password.**
  When the bank parks a valid login on its fraud-prevention notice, the sidecar
  returns `FRAUD_ACK_REQUIRED` and the app tells the user to validate the notice
  on the bank's website and retry, instead of claiming the credentials are wrong.
- **A Trade Republic portfolio answer that errors no longer wipes the account.** An
  error frame, or a payload the adapter could not parse, was counted as an
  authoritative empty portfolio: every holding was deleted and the day's snapshot
  recorded the securities at zero, with a PEA reduced to its cash pocket. Such an
  answer now leaves the account untouched for that sync, with a warning naming it;
  a genuinely emptied portfolio still persists.
- **An Amundi account holding two share classes of the same fund now syncs.**
  Amundi does not always put an ISIN in `codeIsin` — on employer funds it holds
  the AMF code — so the holding was keyed on a slug of the fund label, capped at
  30 characters. Two share classes of one fund differ only in their last word, so
  both truncated to the same key, the collision guard correctly refused to merge
  two different funds, and the entire sync failed with `INVALID_DATA` on a
  payload that was perfectly valid. The line's own `codeFonds` is now used
  between the ISIN and the label, and the guard stays behind it.

### Added

- **Editable cost basis for imported crypto wallets (#59).** A wallet/exchange
  holding starts with its average buy-in set to the market price at import time,
  which zeroes out gain/loss on existing holdings. The holding editor now lets
  you correct it by entering either the average buy-in **or** the total invested
  — the two stay in sync through the quantity. For synced accounts the quantity
  is read-only (it's owned by the chain/exchange), so only the cost basis
  changes, and the corrected value survives future syncs. Dashboard, P&L and KPIs
  then reflect what you actually invested.
- **BNB Chain support and EVM multichain wallets.** On-chain wallets gained an
  `EVM` chain that tracks a single `0x` address across every enabled EVM network
  — Ethereum, BNB Chain, Polygon, Arbitrum, Optimism, Base and Avalanche —
  reporting each native coin (ETH, BNB, POL, AVAX…) plus curated ERC-20/BEP-20
  stablecoins, all over keyless public RPCs (no API key). Balances aggregate by
  symbol across chains. Existing Ethereum wallets are migrated to `EVM`
  automatically, keeping their history — including their display name, which is
  relabelled from "ETHEREUM Wallet" to "EVM Wallet" (custom labels untouched). See
  [ADR](docs/decisions/2026-07-17-evm-multichain-wallets.md).
- **HTTPS for the Docker stack** via an opt-in `tls` compose profile running
  Caddy in front of the app (`docker compose --profile tls up -d`). Caddy picks
  the certificate strategy from `PICSOU_DOMAIN` alone: a real domain gets a
  fully automatic Let's Encrypt certificate, while a LAN IP or `.local` name
  gets one from Caddy's built-in CA (install its root once per device). This
  unblocks Enable Banking, which rejects plain-HTTP callback URLs for
  PRODUCTION applications — previously no Docker deployment could sync banks.
  The profile is off by default so it cannot collide with an existing ingress
  proxy. An optional overlay, `docker/docker-compose.no-http.yml`, removes the
  plain-HTTP `:8080` publish once TLS is confirmed working — pass it as a second
  `-f` alongside the base compose file.
- **HTTPS frontend development mode.** Vite uses trusted local `mkcert`
  certificates from `frontend/.local/certs/` when present and otherwise falls
  back to a generated self-signed certificate. Local Enable Banking callbacks
  and Playwright URL examples now default to `https://localhost:5173`.
- **CSV transaction import for investment accounts (PEA/CTO)** and **realized
  P&L on closed positions**, computed on the fly with the average-cost method
  (#38, #43).
- **German and Spanish translations.** Supported languages are centralized in a
  locale registry (`SUPPORTED_LOCALES`); selectors and `Intl` formatting derive
  from it (#32).
- **Build version surfaced** in Settings → About and `/actuator/info`.
- **More logos on account cards.** Trade Republic accounts now carry the broker's
  mark, and on-chain wallets — whose provider is a bare ticker, so no provider
  logo can match — show a blockchain mark by default. A wallet held on a Ledger
  can be switched to the Ledger logo from the account form, next to the color
  picker; the choice is stored on the account, so it follows every device and
  family member. Existing wallets are backfilled by a migration.
  See [feature notes](docs/features/bank-logos.md).

### Changed

- The budget section's single 7-tab page was replaced by the nested-route IA above, and recurring
  detection was rewritten around canonical merchant identity (it previously drifted on the raw
  bank counterparty and never auto-acted).
- **HSTS is now opt-in in Docker (`HSTS_ENABLED`, default off).** Nginx
  previously sent `Strict-Transport-Security` unconditionally, including on
  plain-HTTP deployments. Combined with a locally-issued certificate that is a
  lockout trap: the browser remembers the policy, then refuses to offer the
  "proceed anyway" bypass, leaving no in-app recovery. Deployments behind a
  publicly-trusted certificate should set `HSTS_ENABLED=true` to restore the
  previous behavior.
- **The documented Docker Enable Banking callback is now `https://`.**
  `docker/.env.example` previously suggested `http://your-nas-ip:8080/sync/callback`,
  which Enable Banking rejects for PRODUCTION applications — the only mode that
  lists real banks. `docs/features/bank-sync.md` likewise no longer presents a
  plain-HTTP deployment as a supported option for bank sync.
- **UI controls realigned to the shadcn theme radius.** Pill-shape overrides on
  buttons, chips, and tabs were reverted to the theme tokens; Mira
  design-system pass completed with a sidebar style toggle (#46).
- **PnL no longer counts outstanding debt as an investment loss (#18).** Loans
  contribute 0 to `pnl` in every aggregation path (history points, live PnL,
  MCP `get_profit_and_loss`); `rangePnl` compares only holdings priced on both
  sides of the range; allocation percentages divide by their own side of the
  balance sheet (assets by total assets, liabilities by total liabilities).
  Net-worth totals are unchanged — loans remain liabilities. The dashboard
  chart is now titled by wealth mode instead of "Gain / Loss", its tooltip
  shows the backend's debt-neutral gain/loss, and a new Liabilities card lists
  loans separately.

### Fixed

- **Dividend and fee transactions no longer look like purchases.** When a manual
  transaction has a ticker but no supplied or resolved name, the frontend now derives
  its translated fallback label from `txType`. The backend persists only the canonical
  ticker or instrument name, so descriptions no longer embed French UI text (#108).
- **Manual transaction annotations can no longer overwrite synced account state (2026-08-31).**
  Adding, editing, or deleting a manual transaction on a synced account now leaves provider-owned
  holdings, balance, and snapshots untouched. Transaction-derived state is reserved for manual
  accounts. CSV transaction import now accepts only manual investment accounts and rejects synced
  investment accounts before caching a preview or saving rows (#107).
- **Investment accounts holding unpriceable securities no longer display a
  partial value.** They fall back to the broker's reported total instead of
  showing only cash and the holdings resolved by the public price provider.
- **Dropdown options were unreadable in dark mode.** Native `<select>` popups
  (account type, currency, bank country, CSV import mapping, property type…)
  don't honour a translucent background — the browser falls back to an opaque
  white popup while the option text stayed the light color meant for a dark
  background, making the list nearly invisible. Every select now uses an
  opaque background/text pair plus a `color-scheme` hint so the native popup
  renders legibly in both themes.
- **A PEA held through ETFs could display 0 €, graph included.** Picsou asked OpenFIGI
  which listings an ISIN maps to and picked one by exchange priority — but OpenFIGI
  returns every listing of an instrument and knows nothing about which one Yahoo quotes,
  and no ordering predicts it: `IE000BI8OT95` (Amundi Core MSCI World) resolved to a US
  OTC ticker Yahoo has delisted, while two other Irish ETFs need exactly that US OTC
  listing to be priced at all. A holding that cannot be priced is excluded from its
  account's total, so an account whose every line resolved that way was worth nothing —
  which is what a PEA of UCITS ETFs, all domiciled in Ireland or Luxembourg, looks like.
  The pick is now verified against Yahoo, and when it has no quote, Yahoo's own search
  for the ISIN decides; a pick is only ever replaced by a symbol that actually quotes, so
  a rate-limited Yahoo can never downgrade a working one. Positions already stored with a
  raw ISIN as their ticker — what an OpenFIGI outage or its 25 requests/min keyless limit
  leaves behind, and which nothing ever revisited — are re-resolved once at startup.
  See [feature notes](docs/features/ISIN_TO_TICKER_CONVERSION.md) and the
  [ADR](docs/decisions/2026-08-10-yahoo-verified-isin-tickers.md).
- **Business-oriented banks never appeared in the bank search.** Picsou asked
  Enable Banking only for retail (`personal`) institutions, so BaaS and
  professional banks — Swan among them — were invisible in the picker even
  though the account existed and the credentials were valid, with nothing to
  distinguish that from a misconfiguration. The catalog is now fetched
  unfiltered, each bank's PSU type is read from the provider and carried through
  the connection flow so the consent page presents the right login, and
  business-only banks are marked with a **Pro** badge in both bank pickers.
  See [feature notes](docs/features/bank-sync.md).
- **Property valuation failed for every commune.** The Cerema response is ~265 KB, just past
  the HTTP client's 256 KB default buffer, so the body was never assembled. Worse, the error
  was swallowed and reported as "no comparable transactions in this municipality" — pointing
  at the address rather than at the transport. The buffer is raised, and a source that cannot
  be reached now says so instead of impersonating an empty market.
- **A property with no valuation showed 0 € and a 100% loss.** It now falls back to its cost
  basis until an estimate succeeds; the fallback only ever lifts a zero.
- **Real-estate gain/loss ignored acquisition costs.** Account cards measured the gain against
  the purchase price alone; French notary fees alone run 7-8% of a purchase, so every property
  overstated its gain by that much. It is now measured against the full cost basis.
- **Saving real-estate metadata on a property that had none violated a NOT NULL constraint**
  (`real_estate_metadata.member_id`). Never surfaced because no client called the endpoint.
- **A price provider outage no longer blanks positions, invents a loss, or writes
  a zero into your history.** After a restart, a rate-limited CoinGecko left the
  largest lines of a crypto account with no price: they dropped out of the account's
  value while their full purchase cost stayed in the cost basis, so an untouched
  account reported **-85%** — and a sync running at that moment stamped a **0 €**
  balance into that day's net-worth snapshot, which nothing later corrected. Three
  changes: prices now fall back to the last one recorded (up to 7 days old, shown
  with a marker and its date instead of a dash); an asset that cannot be valued at
  all is excluded from the cost basis as well as the value, so the percentage stays
  honest; and a sync that can value nothing refuses rather than recording a zero.
  A resync repairs an already-recorded zero for the current day. See the
  [ADR](docs/decisions/2026-08-01-last-known-price-fallback.md).
- **Picsou stops provoking the rate limits it then suffers from.** Reads used to
  issue one price request per holding on every page render and retry immediately on
  failure, so a brief 429 sustained itself for hours. Prices are now resolved one
  batch per page, a failed ticker is left alone for a minute, CoinGecko calls pause
  while a 429 is in force, the hourly refresh finally covers tickers held *inside*
  accounts (previously only account-level ones, i.e. never the crypto ones), and the
  startup backfill skips history it already has instead of re-downloading a year of
  it at every boot.
- **The GitHub link in Settings → About now points to the right repository.** It
  linked to `github.com/cloeille/picsou`, which does not exist; the repository is
  `github.com/cloeille/picsou-finance`.
- **Restoring several tabs at once no longer logs you out everywhere.** When
  multiple tabs were restored together they each presented the same "Remember
  Me" token; the first request rotated it and the rest looked like a replayed
  (stolen) token, so theft detection revoked the whole series and every tab was
  logged out. `validateAndRotate` now serializes the rotate path with a
  row-level lock (`findBySeriesIdForUpdate`) and remembers the immediately-previous
  token hash, accepting it for a short grace window
  (`app.persistent-session.rotation-grace-seconds`, default 30s). The window is
  **anchored** to the rotation that opened it — a previous-token acceptance does
  not advance it — so every tab in the burst is tolerated (not just the first
  two) and replaying the previous token cannot slide the window forward. A token
  presented after the window still trips theft detection (migration `V58`).
- **Bourse Direct positions no longer appear at €0 when an ISIN has no live
  quote.** Dashboard totals now reuse the same atomic account valuation as
  account cards and history. A guarded migration also restores per-position EUR
  values from early connector data only when every stored price reconciles with
  the broker's account total minus cash; ambiguous legacy quotes remain unset.
- **Opening `/login` after a restart no longer flashes the form when you have a
  session.** `isAuthenticated` mirrors `sessionStorage`, which is wiped on every
  tab/browser close — but the HttpOnly cookies can keep a "Remember Me" session
  alive for 90 days. Only `RequireAuth` probed the cookie-backed session, so
  navigating straight to `/login` showed the login form even though the session
  was restorable. `PublicOnly` now runs the same probe (shared query key, so
  it's a single request) and redirects into the app when the session
  rehydrates; the mid-login MFA challenge page opts out (`probe={false}`).
- **Wallet sync and removal failures now say why.** Both buttons reported nothing
  at all when they failed — the row simply re-enabled, and the delete dialog sat
  there — so a `422` from an RPC outage was indistinguishable from success. The
  reason is now shown against the wallet that failed, and inside the delete
  dialog, matching the add-wallet form.
- **A bad price response can no longer cost a day of history.** The daily
  snapshot job is transactional and looped over every account without a guard, so
  one malformed CoinGecko reply would have aborted the remaining accounts and
  members *and* rolled back the snapshots already taken. Each account, member and
  backfilled ticker is now guarded individually. Relatedly, a genuine bug in the
  price adapter is no longer swallowed as "no prices available" — only real
  upstream outages are.
- **A price-provider outage can no longer zero a wallet's balance.** If no asset
  in a wallet could be priced, the sync recorded a 0 EUR balance and stamped a 0
  snapshot for that day — flattening the net-worth chart for what was a transient
  outage, and doing it quietly because the holdings themselves were preserved.
  That sync now fails instead, leaving the previous balance intact. A partial
  outage still records a partial total.
- **One bad price no longer blanks the intraday chart.** A failure fetching
  intraday prices for a single ticker returned a server error for the whole
  chart; that ticker is now omitted and the rest still renders.
- **Invalid wallet addresses fail fast with a clear error.** Adding a wallet with
  a malformed address — or no address or chain at all — reported a `422` "could
  not sync, please try again later", inviting a retry of input that can never
  succeed, after a pointless call to the chain's RPC. The format is now checked
  up front and comes back as a `400` naming what was expected — and the crypto
  wallet form actually displays it, where it previously swallowed add failures
  and simply appeared to do nothing.
- **CoinGecko outages are diagnosable.** A failed price fetch returned an empty
  map indistinguishable from "nothing to price", logged as one opaque line.
  Failures are now classified — rate-limit, server error with status and body,
  timeout with its duration, or an unexpected error with its stacktrace — and
  always name the tickers involved. Prices still degrade to "unvalued this
  cycle" rather than failing the sync, which is what keeps a price blip from
  touching holdings or their cost basis.
- **Ethereum wallet balances sync again.** The hard-coded `cloudflare-eth.com`
  RPC was deprecated and started returning an HTTP 200 JSON-RPC error for
  `eth_getBalance`, which the adapter read as a 0 balance — wallets appeared to
  sync but showed nothing. Switched to `ethereum-rpc.publicnode.com`.
- **On-chain wallet adapters no longer report a false 0 on RPC failure.** Both
  the Ethereum and Solana adapters read the JSON-RPC `result` with `path(...)`,
  which turned an `error` payload (rate-limit, deprecated method, node outage)
  into a silent 0 balance rather than a sync error. They now validate the
  envelope — a present `error`, a missing `result`, or an empty response throws
  and surfaces as a `422` sync failure instead of corrupting the balance. A
  genuinely empty wallet still reads 0. On Solana this covers both the native
  SOL and the SPL-token call, and sync failures now preserve their root cause in
  the logs.
- **Wallet sync distinguishes bugs from routine RPC failures.** `WalletSyncService`
  now logs unexpected errors (NPE, etc.) at `ERROR` with a full stacktrace instead
  of a one-line `WARN`, so a real bug can't hide as a transient sync; the friendly
  `422` shown to the user is unchanged. A malformed SPL token balance or an
  unexpected token-list shape is logged and skipped (SOL and other tokens still
  sync) rather than silently dropped, and a malformed Ethereum hex balance now
  fails the sync with a clear message instead of an opaque error. Batch resync
  (`resyncAll`) reports per-wallet outcomes, so the scheduler logs which wallets
  failed and the MCP wallet-sync tool answers with the real success count.
  `WalletRpcException` now also has a dedicated `GlobalExceptionHandler` mapping
  (generic `422`) as defense-in-depth, so a bad RPC response can never surface as a
  raw `500` even on an unwrapped call path.

### Security

- **Enable Banking session ids are no longer written to logs in the clear.** The
  raw session id (stored as `Requisition.requisitionId`) was printed by several
  sync log statements; it is now replaced with the non-sensitive requisition
  database id in `SyncService`, and with a short non-reversible SHA-256
  fingerprint in the low-level connector where only the raw value is available.
  A new `LogSanitizer.fingerprint(...)` helper keeps the fingerprints stable so
  log lines can still be correlated during debugging. Defense-in-depth against
  log aggregators with weaker access control than the primary database (#44).
- **At-rest encryption now pins UTF-8 and validates the key length at startup.**
  `CryptoEncryption` encoded/decoded secrets with the platform-default charset.
  A single JVM with a stable charset round-trips fine, but the moment the
  charset differs across the boundary — a non-UTF-8 JVM writing and a UTF-8 one
  reading (or vice versa), or interop with any UTF-8 consumer — a non-ASCII
  secret (e.g. an accented passphrase) decodes to garbage. Both directions now
  pin `StandardCharsets.UTF_8` for deterministic behaviour. (Migration note:
  any non-ASCII ciphertext written by a *non*-UTF-8 JVM before this change would
  now read back mangled — effectively impossible on Java 21, whose default is
  UTF-8, unless `-Dfile.encoding` was overridden.) `CRYPTO_ENCRYPTION_KEY` is
  also validated at bean construction — an invalid-base64 or wrong-length key
  fails fast with a clear message instead of silently selecting a weaker AES
  variant or throwing a cryptic `InvalidKeyException` at the first
  encrypt/decrypt.

### Notes

- See [`docs/features/budget.md`](docs/features/budget.md) and the ADRs
  [merchant KB & budget IA](docs/decisions/2026-06-09-merchant-kb-and-budget-ia.md) (this redesign)
  and [budget cycle & categorization](docs/decisions/2026-06-02-budget-cycle-and-categorization.md)
  (the original foundation).
- Categorization stays **100% offline** — no ML, no third-party categorization API (privacy).
- Custom reports remain out of scope for this release. (The embedded MCP server arrived on the
  1.0.x line and is carried into this release — see [`docs/features/mcp-server.md`](docs/features/mcp-server.md).)

### Database migrations

- **V33** — budget foundation (categories, rules, `budget_settings`)
- **V34** — envelopes / budgets
- **V35** — recurring series
- **V36 / V37** — inherited from the 1.0.x line (`transaction.name`, then access-keys + embedded
  MCP server); see [1.0.7] below. The budget branch reserved V33–V35, so these slot in above it.
- **V38** — budget categorization foundation (`category.parent_id`/`slug`,
  `transaction.merchant_label`, `budget_settings.kb_version`/`logo_fetch_enabled`)
- **V39** — merchant knowledge base (`merchant_brand`, `merchant_alias`,
  `transaction.merchant_brand_id`, 137-brand seed)
- **V40** — recurring v2 (`confidence`, amount range, `is_variable`, `previous_amount`,
  `price_changed_at`; `(member_id, lower(label))` unique index)

## [1.0.13] — 2026-07-07

### Changed

- **Setup, sync, and family safeguards improved (#29).** Hardening pass across
  the setup wizard, sync flows, and family management.

## [1.0.12] — 2026-07-07

### Fixed

- **Finary sync differentiates error types and retries transient failures
  (#27).**
- **Docker zero-config first boot works without a `.env` file** — the compose
  `env_file` entries are marked optional.

## [1.0.11] — 2026-07-05

### Added

- **Bank logos on account cards.** Enable Banking institution logos are shown
  as circular avatars, falling back to the account color when absent.

### Fixed

- **Remember Me hardening.** Persistent-session revocation is honored on
  `/auth/refresh`; sessions survive tab/browser restarts; security regressions
  in session restore closed; logout failures surface a toast instead of
  failing silently.
- **Trade Republic tickers.** Centralized XF000 crypto detection with legacy
  ticker backfill, generalized ISIN parsing (crypto exchange suffixes),
  resolved ticker `FORBIDDEN` errors and null Bitcoin ISIN names.

### Changed

- **Flyway `out-of-order` enabled** so cross-branch migrations apply cleanly.

## [1.0.10] — 2026-06-29

### Fixed

- **Enable Banking `FAILED` sessions auto-retry** on the next sync instead of
  staying stuck; Trade Republic `compactPortfolioByType` fixed.

## [1.0.9] — 2026-06-27

### Fixed

- **Finary import mapping** type dropdown includes `LOAN` and `REAL_ESTATE`.

## [1.0.8] — 2026-06-27

Security release: remediations from a 2026-06-27 security audit, the login
username-enumeration fix, and import/build fixes.

### Security

- **Login no longer leaks which usernames exist (GHSA-ww5m-pxgq-8qq6, CWE-208).**
  An unknown username now runs a decoy bcrypt comparison so its response latency
  matches a wrong-password attempt, closing the enumeration timing oracle.
- **Goals can no longer read another member's accounts (IDOR, CWE-639).**
  `GoalService.create`/`update` resolve account ids through a member-scoped
  finder instead of the unscoped `findAllById`, so a member cannot attach — and
  read the live balance of — accounts they do not own.
- **Admin password reset now invalidates the member's existing sessions
  (CWE-613/640).** `POST /api/auth/activate/{token}` is the shared sink for
  new-member activation, admin-initiated password reset
  (`FamilyService.resetPasswordToken`) and admin-recovery completion. It set the
  new password hash but — unlike self-service `change-password` — never bumped
  `tokenVersion` or revoked persistent sessions, so after an admin reset a
  (possibly compromised) member's old access/refresh JWTs and Remember-Me cookies
  stayed valid. `activate()` now bumps `tokenVersion` and calls
  `PersistentSessionService.revokeAllForUser`, mirroring `change-password`.
- **Closed a login timing oracle for pending-activation members (CWE-208).** An
  invited-but-not-activated member has a blank `password_hash`, and
  `passwordEncoder.matches(pw, "")` short-circuits without running bcrypt — making
  that path measurably faster than the unknown-user and wrong-password paths and
  letting an attacker tell a "pending-activation profile" apart from "no such
  user". `POST /api/auth/login` now runs the same dummy-hash bcrypt round when the
  stored hash is blank and fails exactly like a wrong password, so all three
  failing paths are timing-indistinguishable. Behavior for activated users is
  unchanged.
- **Static assets keep their security headers.** The nginx cache block no longer
  drops `nosniff`/CSP/`X-Frame-Options`/HSTS for `.js`/`.css` responses.

### Fixed

- **Scoped MCP tools work again — the security context now survives the
  servlet→tool thread hop.** Spring AI runs `@Tool` methods on a Reactor
  scheduler thread, but `AccessKeyAuthFilter` authenticates the `psk_` key on the
  Tomcat servlet thread by setting `SecurityContextHolder` (a `ThreadLocal`). The
  tool thread therefore saw no `Authentication`, so `ScopeEnforcementAspect`
  found no scopes and every scoped `tools/call` failed closed with "missing
  scope" — even for keys that held the scope. A `SecurityContextThreadLocalAccessor`
  is now registered with the Micrometer `ContextRegistry` and Reactor's automatic
  context propagation is enabled (`McpSecurityContextPropagationConfig`), so the
  context is captured at subscription and re-installed around tool execution. The
  accessor self-clears on every reset/close path, so a pooled scheduler thread
  never leaks one request's identity into the next. See
  [docs/lessons/thread-local-context-across-async-hop.md](docs/lessons/thread-local-context-across-async-hop.md).
- **Finary loan accounts are now imported (issue #11).** Loan/mortgage accounts
  are exposed by Finary through a dedicated `/loans` endpoint, not the portfolio
  `credits`/`credit_accounts` categories that the API sync queried — so they
  never appeared in the import preview and were never synced. The sync now also
  calls `FinaryApiClient.fetchLoans()` and adapts each entry to the common
  account shape under a synthetic `loans` category, so loans flow through the
  normal preview/mapping/execute pipeline and map to `AccountType.LOAN`. The
  outstanding amount is stored as a negative balance (a loan is a liability).
- **Frontend `Transaction` types declare the `name` field (#12).** A `name`
  field added to transactions wasn't declared on the TypeScript interfaces,
  breaking `tsc -b` (and the Docker image build) on `main`.

## [1.0.7] — 2026-06-04

Patch release: renumbers the new `transaction.name` migration so it no longer
collides with the 1.1.0 budget branch.

### Changed

- **The `transaction.name` migration moves from `V33` to `V36`.** `V33`–`V35`
  are reserved by the 1.1.0 budgets branch (`budget_foundation`,
  `budgets_envelopes`, `recurring`), so the migration introduced in 1.0.6
  collided — a dev database on the budget timeline rejected it on a Flyway
  checksum mismatch, and a future `main` ↔ `1.1.0` merge would have carried two
  `V33` files. `V33__transaction_security_name.sql` is renamed to
  `V36__transaction_security_name.sql` (the next free slot after the budget
  migrations); the SQL is unchanged. Upgrade directly to 1.0.7 from ≤ 1.0.5 so
  the column is only ever applied as `V36`.

## [1.0.6] — 2026-06-03

Patch release: manual investment entry accepts an ISIN, and positions gain a
human-readable name instead of a bare ticker.

### Added

- **Enter a position by ISIN.** The "Ticker or ISIN" field on manual investment
  entry now accepts a 12-character ISIN. `ManualTransactionService` resolves it
  to a Yahoo ticker and display name via `OpenFigiIsinConverter` at write time,
  so an ISIN entry and the equivalent ticker entry merge into a single position
  and Yahoo pricing keeps working.
- **Positions carry a first-class name.** A nullable `transaction.name` column
  holds the human label, and `HoldingComputeService` names each position from the
  most recent transaction that carries one — guarded so a nameless manual entry
  never erases a bank-synced name. The raw ticker no longer leaks into the Name
  column.

### Database migrations

- **V33** *(renumbered to `V36` in 1.0.7)* — nullable `transaction.name` column.

## [1.0.5] — 2026-06-03

Patch release: closes a session-bleed where, on a shared browser, logging in as a
2FA-protected user could drop you onto a *different* (no-MFA) member's account.

### Fixed

- **Logging in as a 2FA user no longer lands you on someone else's account.** On a
  shared browser still holding a leftover "Remember Me" cookie for a *no-MFA* account,
  a 2FA user's login correctly stopped at the TOTP step and issued no session — so the
  next request fell back on the lingering cookie and authenticated the *other* user.
  `POST /api/auth/login` now severs any pre-existing session cookies the moment a
  password is verified while the second factor is still pending, and drops a leftover
  persistent ("Remember Me") cookie belonging to a different user when completing a
  login without Remember Me. A trusted device's own cookie is preserved.
- **The login path now resets per-user client state.** The cache and impersonation
  reset that already ran on logout (1.0.4) now also runs the instant a login
  establishes a session (non-MFA login and MFA verification), centralised in a single
  `resetClientState` helper. This stops a freshly logged-in user from briefly seeing
  the previous user's cached balance/history on a shared browser.

## [1.0.4] — 2026-06-03

Patch release: fixes two issues hitting non-admin family members — a spurious 403
on first login and seeing another member's financial data on a shared browser.

### Fixed

- **A non-admin member no longer gets a 403 / `/error/403` redirect on login.** The
  sidebar called the admin-only `GET /api/family/members` for every user; the global
  403 interceptor then bounced the whole app to the error page. The call is now gated
  on `isAdmin`, so non-admins never hit the admin-only endpoint.
- **A member no longer sees another member's balance and net-worth history.** On a
  shared browser the persisted impersonation target (`activeMemberId`, in localStorage)
  and the user-agnostic TanStack Query cache survived logout, so the next person's first
  login showed the previous user's data. Login and logout now reset the profile store
  and clear the query cache. As defense-in-depth, the client only sends `?memberId` for
  admins, and `HistoryService` enforces account ownership unconditionally (a `null`
  member id is now rejected instead of bypassing the check).

## [1.0.3] — 2026-06-03

Patch release: clearer Enable Banking setup, an honest admin configuration view,
and integration toggles that reflect what's actually configured.

### Changed

- **Enable Banking now asks for a single "Application ID" instead of two near-identical
  fields.** Per Enable Banking's spec the JWT `kid` *is* the application's ID and the key
  file is named `<applicationId>.pem`, so the "Key ID" was never a distinct value — users
  retyped the same UUID twice, an easy way to mis-key one. Both the setup wizard and
  Admin → Integrations now collect only the Application ID and derive the Key ID from it,
  with a hint explaining they're the same value. Existing installs that set
  `ENABLEBANKING_KEY_ID` (env) or have a `key-id` row keep working — `keyId()` honors an
  explicitly-configured value and only falls back to the Application ID otherwise.

### Fixed

- **Admin → Integrations no longer shows Enable Banking as "not configured" when it works.**
  The settings view read raw DB rows while the connector resolves credentials DB-then-env,
  so an install configured via `.env` saw empty fields and a false warning banner. The
  admin view now reads the same resolved provider the connector uses.
- **Integration toggles reflect actual configuration, not just a stored boolean.** An
  integration configured via `.env`/Docker (Enable Banking, Trade Republic, Finary) now
  reports as enabled even with no DB intent-flag set — the toggle is `stored-flag OR
  detected-config` rather than trusting the flag alone.

## [1.0.2] — 2026-06-02

Patch release: fixes a **403** that blocked login and the setup wizard's **Origins**
step when Picsou is served over HTTPS behind a reverse proxy.

### Fixed

- **403 "Request failed with status code 403" over HTTPS behind a reverse proxy.**
  Picsou serves the SPA and the API from the same origin, so login/setup traffic is
  same-origin and should never hit CORS. But Spring's `CorsUtils.isCorsRequest()`
  compares the `Origin`'s scheme/host/port against the request's, and with no
  forwarded-headers handling the TLS-terminated backend saw `http` while the browser
  sent `https` — the scheme mismatch made same-origin requests look cross-origin and
  the fail-closed allow-list rejected them with `403`. The backend now trusts proxy
  headers (`server.forward-headers-strategy: framework`) and the bundled nginx
  preserves the upstream `X-Forwarded-Proto`/`Host`/`Port` instead of overwriting them
  with its own plain-HTTP `$scheme`. Same-origin HTTPS traffic is now correctly
  recognized and the wizard works without pre-seeding `ALLOWED_ORIGINS`.

  > Behind a reverse proxy, ensure it forwards `X-Forwarded-Proto: https`
  > (Caddy, Traefik, Nginx Proxy Manager and Cloudflare Tunnel do by default).

## [1.0.1] — 2026-06-02

Patch release: a crash-recovery fix for invalid account currencies, a dependency
security bump, and Docker image-tagging refinements.

### Fixed

- **Invalid currency codes no longer crash the whole app.** A manual account saved
  with a non-ISO-4217 code (e.g. `AMAT`) made `Intl.NumberFormat` throw a `RangeError`
  in `formatCurrency`; the throw bubbled to the root error boundary and blanked the
  entire UI, leaving the offending account impossible to reach, edit, or delete.
  `formatCurrency` now degrades to `"<amount> <code>"` instead of throwing (which also
  rescues any already-persisted bad account), the account form uses a curated currency
  dropdown with locale-aware labels, and the backend rejects unknown codes with a `400`
  via a new `@ValidCurrency` constraint (`0703274`). Closes #9.

### Security

- **Dependency advisories patched.** `bcprov-jdk18on` 1.78.1 → 1.84 and `poi-ooxml`
  5.3.0 → 5.4.0 (`5a7e776`).

### Changed

- **Docker image tagging.** `main` builds are now published as `latest` and version
  tags drop the `v` prefix (`5f887ce`); deployment docs run from the published GHCR
  images instead of building locally (`50dc0e1`).

## [1.0.0] — 2026-06-02

First stable release. Builds on the MVP (commit `37920d1`) with multi-member
families, 2FA + persistent sessions, a zero-config setup wizard, bank/broker/crypto
integrations, loan amortization, GDPR data export, savings-goal trajectories,
per-holding security insight, and hundreds of refinements across security,
internationalization, and mobile responsiveness.

### Added

#### Multi-account family
- **Family members & roles.** New `FamilyMember` entity, `UserRole` enum, sharing
  entities, and per-row `member_id` foreign keys across all financial tables
  (`d95b7b7`, `d7abdf2`).
- **Member-scoped services.** All services, controllers, and repositories scope
  queries by `memberId`, with admin override for impersonation (`68a97ba`,
  `2dbbeb6`).
- **`UserContext` helper.** Single source of truth for "who is the current user
  and which member are they viewing?" (`050c49d`, `c548b7f`).
- **Family API & UI.** `FamilyController`, `FamilyViewController`, family stores,
  sidebar, and pages for creating members, switching profiles, and viewing
  shared resources (`a5308e8`, `a3ee1c0`).
- **Username change with token rotation.** Settings → Profile lets a user rename
  themselves; access/refresh JWTs are re-issued so the session doesn't drop
  (`7f8c988`, `3454307`).
- **Admin members management.** Admins can invite, activate, reset password, and
  reset 2FA for other members (`6a3c978`, `36ef439`).
- **Create members from the Admin page.** Admin → Members can now create new
  users directly, deriving the login from the display name (`e305096`).
- **Delete members with an active account.** Admins can remove a member even
  when that member still owns an account, without hitting a
  `TransientObjectException` (`a55dfb2`, `682a6f3`).

#### Two-factor authentication & persistent sessions
- **TOTP 2FA.** `UserMfa`, recovery codes, anti-replay window, full enrolment
  wizard, and verification challenge page (`98243c5`, `ccddd88`, `6dd476a`,
  `a95d752`, `5f60ce5`, `c59a439`).
- **Remember Me / persistent sessions.** Rotating tokens with theft detection,
  silent re-login filter, and admin force-disable (`6c1ae82`, `a481128`,
  `5f724e6`, `7afd7d0`).
- **MFA-aware controllers.** `MfaController` (step-up reauth) and
  `SessionController` (list/revoke active sessions) (`0df1f68`, `7afd7d0`,
  `db40cf6`, `07a4fff`).
- **Stateless JWT invalidation on password change.** New `token_version` claim
  bumped on password change; persistent sessions revoked, refresh+access cookies
  re-issued (`056a900`).
- **Admin password recovery.** `ADMIN_RECOVERY_ENABLED=true` triggers an
  `ApplicationRunner` at boot that mints a 1-hour activation token for the admin
  account, bumps `tokenVersion` to invalidate active sessions, and prints the URL
  to the logs. The login page points the operator to the console reset link while
  recovery is active. Documented in `docs/features/admin-recovery.md` (`9297246`,
  `cd3d88e`).

#### Setup wizard (zero-config first launch)
- **Guided first-boot flow.** `SetupController`, `SetupService`, `SetupFilter`,
  audit log, and `AppSetting` key/value store let admins complete admin account,
  security (CORS, secure cookies, encryption key), and integrations setup with no
  env-var editing (`627533a`).
- **Per-integration mini-wizards.** Enable Banking (5-step keypair flow),
  BoursoBank, Trade Republic, Finary, and crypto-exchange setup pages (`627533a`).
- **CORS reload from environment.** `POST /api/admin/settings/cors/reload-from-env`
  plus a "Reload from environment" button in the admin Security panel — an escape
  hatch when the operator changes the public URL after the wizard ran (`9297246`).

#### Security insight (per holding)
- **Asset type + ETF composition.** `SecurityInsightService` classifies a holding
  (stock / ETF / …) and, for ETFs, surfaces top companies, country, and sector
  breakdowns inside the holding detail modal (`befb13d`).
- **Boursorama composition provider.** Composition is resolved and parsed from
  Boursorama (302-redirect resolution), the single source after the issuer-holdings
  approach was superseded; the port returns an aggregated `EtfComposition` and the
  per-issuer adapters were dropped (`68caf43`, `1f41932`, `dfb1407`, `ca49378`).
- **Stable i18n keys for sectors/countries.** Boursorama FR labels map to stable
  i18n keys with a graceful fallback to the raw label when a key is missing
  (`8bdfc4f`, `bdecde3`).
- **Block / line composition views.** A small per-section toggle switches each
  composition between labeled blocks and a slim colour bar + wrapping legend; the
  line view keeps the breakdown readable on phones (`a66f043`, `0225a25`).

#### Integrations
- **BoursoBank** *(disabled in 1.0.0)*. Python sidecar (Selenium-based),
  `BoursoAdapter`, `BoursoController`, sessions table, V23 migration shipped but
  the sidecar and all UI entry points are gated off until the integration is
  finished (`b953e55`).
- **Trade Republic compact portfolio.** `compactPortfolio` with `secAccNo` for
  portfolio sync; deduplication when multiple ISINs map to the same ticker
  (`91972b6`, `1b91abf`).
- **Finary.** Full Finary API import + auto-sync, holdings preservation across
  syncs, manual-transaction protection, daily scheduler, proactive TOTP detection
  in the Add Account modal (`6c9777e`, `93c7ee0`, `0328533`, `1faa1d8`, `0f4bf07`,
  `fbeb155`).
- **Powens** *(experimental, disabled in 1.0.0)*. `PowensBankConnector` ships in
  the codebase but is untested end-to-end; `@Primary` was removed so Enable
  Banking remains the canonical `BankConnectorPort` even when `POWENS_CLIENT_ID`
  is set (`6c9777e`).
- **Crypto exchanges.** Binance integration via `CryptoExchangePort` (`b70b2aa`,
  `aab51c4`).
- **On-chain wallets.** Bitcoin (xpub, zpub, output descriptors), Ethereum, and
  Solana via dedicated adapters (`b70b2aa`, `2eda584`, `4b51f32`).
- **Solana SPL token support.** `SolanaWalletAdapter` also calls
  `getTokenAccountsByOwner` and surfaces known stablecoins (USDC, EURC, USDT)
  alongside the native SOL balance. `WalletPort.fetchBalance` → `fetchBalances`
  returning `List<WalletBalance>`; Ethereum and Bitcoin adapters adapted to the
  list signature (`9297246`).
- **OpenFIGI ISIN → ticker resolver** for Yahoo Finance prices (`0bf43c6`).

#### Loans
- **On-the-fly amortization.** `LoanAmortizationService` derives the schedule from
  loan inputs without storing a row per month; the UI renders a progress card,
  monthly breakdown, cost summary, and amortization chart (`52aa8e5`).
- **Extra loan fields.** V27 migration adds APR, fees, and supporting columns on
  `Debt` (`52aa8e5`).

#### Manual transactions
- **CRUD endpoints.** `POST` / `DELETE /api/transactions/...`, with the manual
  flag preserved across re-syncs (`969ba10`, `93c7ee0`).
- **Investment transactions.** Holdings auto-fill; BUY/SELL drive position
  derivation via `HoldingComputeService` (`a12321a`, `4f534ac`, `9b144d8`,
  `210d758`).
- **AddTransactionModal** with hooks, error handling, and a TransactionsList
  delete action (`429eca0`, `b5b1d41`).

#### Goals
- **Donut year cards.** Year grid view rendered as donut cards using `oklch` CSS
  vars (`f30d77b`, `33bbcf5`, `a3f9168`).
- **Ideal target trajectory.** The goal detail chart draws an ideal-pace line
  anchored at the baseline, plus an at-current-pace projection, and crops to the
  goal's `createdAt` instead of the full history window; the X axis is now a true
  time scale so uneven date spans render cleanly (`a865c37`, `1fb6ff8`, `25ef6bd`,
  `1f4a9d4`).
- **`isOnTrack` from cumulative objective.** On-track status is derived from the
  cumulative past-month objective vs. effective contributions, giving the benefit
  of the doubt when there is no past data (`3f4ec38`).
- **Flexible contribution editing.** Comma- or point-decimal inputs, side-panel
  calendar editing, and history backfill for manual contributions (`55737ad`).

#### GDPR data export
- **Self-service export** of profile, accounts, holdings, transactions, goals,
  debts, wallets, sharing settings, bank connections, and balance snapshots in
  JSON + CSV, gated by re-authentication and rate-limited (`d0933ac`, `3f58502`,
  `9287d47`, `66a274a`, `22dd58b`).

#### History, debts, real estate
- **History/PnL endpoints**, debts, real estate metadata, error pages, mobile
  nav, sync modal (`dad9bea`).

#### Holdings UX
- **Edit & detail modals**, empty-chart state with intraday support (`de40df0`).

#### Other
- **Mandatory encryption** of secrets at rest (`6c1ae82`, `6c9777e`).
- **Theme persistence** across sessions (`6c9777e`).
- **All-in-one Docker image** with supervisord, dev hot-reload Dockerfiles,
  slimmer `tr-auth` sidecar (`cd651e6`).
- **GHCR publishing.** CI publishes per-branch images on every push and ships the
  `tr-auth` sidecar image alongside the main app (`24dfeb7`, `751160e`).

### Changed

- **Frontend rewrite** with shadcn/ui and a feature-based architecture (`33a384c`).
- **Branding** — the frontend package is now `picsou`, with a black-logo favicon
  (`4c4ca66`).
- **Icon migration** from hugeicons to `lucide-react` (`f3bb858`).
- **Locale-aware formatting** helpers via `getLocale()` (`3b9b0f4`); all remaining
  date displays routed through locale-aware formatters (`37b2cab`); date inputs
  honor the configured date-format setting via a hybrid native/desktop
  `DateInput` (`d66ff93`).
- **Centralized error formatting.** Backend messages are English and surfaced
  through a single friendly frontend formatter (`formatApiError`, which accepts an
  i18next `TFunction`) (`b682a0e`, `c04b4b0`).
- **Add Account modal** unified with embedded sync wizards (`7a96584`).
- **Layout, sidebar, dashboard, account detail** redesign + updated demo data
  (`001551f`).
- **Mobile responsiveness** across the whole app (`5017206`).
- **License** changed from MIT to Apache 2.0 + Commons Clause (`e9185c9`,
  `25825e5`).
- **Enable Banking setup wizard** — the redirect URI is shown before the
  credentials step so users can whitelist it before generating their Application
  ID / Key ID; the test step warns that EB only activates the application after a
  real bank account is connected (otherwise the test reports a misleading "invalid
  key"); SANDBOX vs PRODUCTION warning banner and a mandatory acknowledgement
  checkbox; PSD2 scope note (current accounts only) in step 1 and `BankSyncTab`;
  sign-in link updated to `https://enablebanking.com/sign-in/` (`9297246`).
- **Trade Republic Add Account** — the PIN field is masked (bullets) like a
  password input.
- **Setup wizard intro** — `HelloGreeting` cadence cut from ~19 s to ~7.8 s, with
  an explicit Skip button and a 5 s watchdog so a stalled font/i18n load can never
  block the wizard (`9297246`).

### Fixed

- **CORS with credentials.** Forbid wildcard origins; default to empty (no
  cross-origin); strip `*` in DB-loaded values; defense-in-depth at parse and
  Spring layers (`f8e92f7`).
- **Independent members private from impersonation (BOLA).** Admin impersonation
  can no longer reach independent members' data; debt `linkedAccountId` lookups
  are member-scoped (`e2ad075`, `cb7cf49`).
- **Goal contributions IDOR.** `/api/family/goals/{id}/contributions` checks
  ownership and sharing visibility (`7236faa`); new manual contribution entries
  are bound to the correct member (`45670e0`).
- **MFA error semantics.** An invalid TOTP / recovery code returns `400`, not
  `401`, so the client doesn't trigger a refresh loop (`68649c5`).
- **Deactivated accounts.** Login/refresh rejects deactivated accounts to stop a
  401 loop (`2780573`).
- **Deleted accounts no longer reappear after sync.** Accounts soft-delete via
  `@SQLRestriction("deleted_at IS NULL")`; sync upserts in `SyncService`,
  `TradeRepublicSyncService`, and `CryptoExchangeSyncService` refuse to resurrect
  removed accounts (`9297246`).
- **Add-account no longer 502s.** Enable Banking polling capped at 4.5 s (3 ×
  1.5 s) instead of 24 s; an unlinked session returns `[]` and the requisition is
  marked `FAILED` so the UI retry button takes over; nginx `/api` locations gained
  60 s read-timeout headroom (`9297246`).
- **FX conversion on prices.** Yahoo responses are FX-converted and the unsafe
  native-price fallback was removed (`f0e0ac1`).
- **Holdings.** VWAP deduplication, coherent live-price math, and correct
  capital-invested in the detail modal (`60c9a75`); null-quantity handling, Spring
  `@Transactional`, N+1 fix (`4f534ac`, `9b144d8`).
- **Dashboard net worth** reads invested capital from `balance_snapshot`
  (`d99e67b`).
- **Account balance edits.** Save errors surface in the month-end balance modal
  (`ecd2fcd`); `POST /{id}/history` is accepted for manual snapshots (`7922fb4`).
- **Family** — delete errors surface in the confirm dialog (`cb4e3a3`); admin
  shows "Administrateur" instead of "Compte indépendant" (`2d50db4`); lazy
  serialization, enum mapping, profile switching (`f152cb9`).
- **Finary** — `TOTP_REQUIRED` reported correctly when the session is flagged
  (`5dca6da`); auto-sync transaction handling and BoursoSync filter (`aaf770d`);
  show all bank connections in SyncAllModal (`ab4faa6`).
- **Auth cookies** SameSite=Lax for Safari iOS compatibility (`3e9e140`); CORS
  PATCH method allowed (`e25f57d`); detailed login error reporting + CORS trace
  logs (`2488771`, `4af867a`); local-network CORS via origin patterns (`2832da3`,
  `2859392`).
- **Wallet** — remove ticker from on-chain wallet accounts to prevent double price
  conversion (`916a128`).
- **Pre-existing test regression.** `SetupServiceTest` stubbed `findByUsername`
  while production calls `findByUsernameWithMember` (`9297246`).
- **Frontend** — TypeScript build errors (`7cb7a3d`); AddTransactionModal reset &
  holdings query (`b5b1d41`); export read-only transaction wrapping (`22dd58b`).

### Security

- **CORS hardening** (see *Fixed*): closed the wildcard-with-credentials
  vulnerability.
- **Broken-object-level-authorization (BOLA) hardening** for admin impersonation
  and member-scoped debt lookups (`e2ad075`, `cb7cf49`).
- **JWT invalidation on password change** via the `token_version` claim.
- **`SecureCookieProvider`** centralizes the environment-aware `Secure` flag for
  cookies (`9570661`).
- **Setup wizard** rejects `*` for CORS allowed origins (`627533a`).
- **Rate-limit buckets** for MFA challenge and data export (`a95d752`, `d0933ac`).
- **Persistent token theft detection** (rotating opaque tokens) (`6c1ae82`).

### Documentation

- **README & SECURITY.md** rewritten; license clarified (`e9185c9`, `25825e5`,
  `42ab61b`).
- **CLAUDE.md** files overhauled with conventions and "don'ts"; English-only rule
  enforced (`fb599a5`, `527a0a4`, `5c4d29d`).
- **IEEE-style 1.0.0 release docs** — SRS, SDD, SDS, STP, and User Manual under
  `docs/release/1.0.0/`.
- **ADRs** — first-launch wizard, tr-auth sidecar slim image, loan amortization on
  the fly, Yahoo FX conversion, and ETF composition via Boursorama (superseding the
  issuer-holdings approach) (`cd651e6`, `52aa8e5`, `627533a`, `ca49378`).
- **Feature notes** across bank sync, loans, setup wizard, intraday chart, manual
  transactions, CORS & cookies, accounts overview, ISIN→ticker, data export, MFA,
  multi-account family, admin recovery, and security insight.
- **Deployment** — GHCR image paths corrected (repo is `picsou-finance`)
  (`f5994f0`).

### Database migrations

- **V23** — `bourso_session` (`b953e55`)
- **V24** — manual transaction fields (`a33d53c`)
- **V25** — `setup_state` (`627533a`)
- **V26** — `setup_audit` (`627533a`)
- **V27** — loan extra fields (`52aa8e5`)
- **V28** — MFA + persistent sessions (`98243c5`)
- **V29** — `app_user.token_version` (`056a900`)
- **V30** — `account.deleted_at` soft-delete + index (`9297246`)
- **V31** — price-snapshot cleanup gate
- **V32** — `goal.history_start` (anchors trajectory charts)

[1.0.0]: https://github.com/Cloeille/picsou-finance/releases/tag/v1.0.0
