<!-- Short on purpose. Details: CONTRIBUTING.md, "Before you open a pull request". -->

## What and why

<!-- What changes, and why. Link the issue: "Closes #123". Features and new bank connectors: the issue where the approach was agreed. -->

## Checklist

- [ ] **One concern**, about 600 changed lines or fewer (lockfiles, changelog, snapshots and fixtures excluded). If bigger, say why it cannot be split: <!-- reason -->
- [ ] **Synced with `main`** (`origin/main` merged in, no conflicts) and **CI is green**; this is a draft until it is.
- [ ] **Tests** cover the behaviour change and its failure case; none depends on today's date (inject a `Clock`).
- [ ] **Migration** (if any): `V<n>` is the next free number on up-to-date `main` (`make new-migration`): <!-- V123, or "none" -->
- [ ] **Docs and CHANGELOG**: feature note / ADR updated, one `changelog.d/` fragment for a user-visible change (CI checks `feat`/`fix`), new i18n keys in all four locales.
- [ ] **UI & design standards** (if touching the frontend): follows [`DESIGN.md`](../DESIGN.md) and `design-guardrails.test.ts` is green.
- [ ] **Not stacked** on another open pull request (or the maintainer agreed: <!-- which one merges first -->).
- [ ] **Bank connector** (if any): synthetic fixtures only, no real account data, and no screenshot, HAR or log from a real account, anywhere in this pull request. The live check below is filled in.

## Live check

<!-- Bank connectors only, delete it otherwise. By you or any customer of the bank (CONTRIBUTING.md, rule 9). Answer "yes", "no" or "not tried". Never an amount, a date, a name, an account number, a log or a screenshot. If nobody could run it, write only that. -->

- Commit, and Docker or desktop:
- Sign-in works, second factor included:
- Every account is there, with the balance the bank shows:
- The latest transactions or positions match the bank's site:
- A second sync works without a new sign-in:

## Self-review

<!-- Which reviewer agent or loop you ran on the full diff, how many rounds, and what it found and you fixed. "None" is a valid answer only for a trivial change. -->

## Design decisions

<!-- The choices a reviewer could question, and why you made them. Say if you used a tool to settle them (for example the grilling skill). -->
