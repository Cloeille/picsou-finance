//! The CSV fallbacks: account balances from a hand-made file, and TR's full transaction export
//! turned into double-entry transactions (also what the sync imports).

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use crate::db::AsDbHandle;
use crate::db::DbHandle;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;

use super::adapter::{
    EXTERNAL_ID_CASH, EXTERNAL_ID_CRYPTO, EXTERNAL_ID_PEA, EXTERNAL_ID_SECURITIES, TrAccountData,
};
use super::sync::{PROVIDER, upsert_account};
use crate::AppState;
use crate::error::{AppError, AppResult};
use crate::ledger::model::{Account, AccountType, CategoryKind, NewTransaction, TransactionType};
use crate::ledger::sync_values::java_trim;
use crate::ledger::{accounts, categorize, holdings, transactions};

const TR_CRYPTO_ISIN_PREFIX: &str = "XF000";

/// `non_eur`: rows the export states in a currency other than EUR, left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub inserted: i32,
    pub skipped: i32,
    pub non_eur: i32,
}

/// BufferedReader.readLine: lines split on \n, \r or \r\n.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        match rest.find(['\n', '\r']) {
            Some(end) => {
                let line = &rest[..end];
                let skip = if rest[end..].starts_with("\r\n") {
                    2
                } else {
                    1
                };
                rest = &rest[end + skip..];
                Some(line)
            }
            None => {
                let line = rest;
                rest = "";
                Some(line)
            }
        }
    })
}

fn big_decimal(text: &str) -> Option<Decimal> {
    if text.is_empty() || text.trim() != text {
        return None;
    }
    Decimal::from_str_exact(text)
        .or_else(|_| Decimal::from_str(text))
        .or_else(|_| Decimal::from_scientific(text))
        .ok()
}

/// "tr_csv_" and the lower-cased name with every run of other characters as one "_".
fn csv_external_id(name: &str) -> String {
    let mut id = String::from("tr_csv_");
    let mut in_run = false;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            id.push(c);
            in_run = false;
        } else if !in_run {
            id.push('_');
            in_run = true;
        }
    }
    id
}

/// importCsv: `name,type,balance` lines (header optional), an unknown type read as OTHER. The
/// accounts saved, in file order; a failure is the 422 "Failed to parse CSV: ...".
pub async fn import_accounts(
    state: &AppState,
    csv: &str,
    member_id: i64,
) -> AppResult<Vec<Account>> {
    let mut tx = state.db.begin().await?;
    let mut saved = Vec::new();
    let mut first_line = true;
    for line in lines(csv) {
        let line = java_trim(line);
        if line.is_empty() {
            continue;
        }
        if first_line {
            first_line = false;
            if line.to_lowercase().starts_with("name") {
                continue;
            }
        }
        let parts: Vec<&str> = line.splitn(3, ',').collect();
        if parts.len() < 3 {
            tracing::warn!("TR CSV: skipping malformed line");
            continue;
        }
        let name = java_trim(parts[0]);
        let type_text = java_trim(parts[1]).to_uppercase();
        let account_type = AccountType::from_str(&type_text).unwrap_or_else(|_| {
            tracing::warn!("TR CSV: unknown account type, using OTHER");
            AccountType::Other
        });
        let Some(balance) = big_decimal(java_trim(parts[2])) else {
            tracing::warn!("TR CSV: invalid balance, line skipped");
            continue;
        };
        let data = TrAccountData {
            external_id: csv_external_id(name),
            name: name.to_owned(),
            account_type,
            balance_eur: balance,
            positions: Vec::new(),
            cash_eur: None,
        };
        let now = state.clock.now();
        match upsert_account(state, &mut tx.as_handle(), &data, member_id, None, now).await {
            Ok(Some(account)) => saved.push(account),
            Ok(None) => {}
            Err(AppError::NotFound(message)) => {
                return Err(AppError::status(
                    http::StatusCode::UNPROCESSABLE_ENTITY,
                    format!("Failed to parse CSV: {message}"),
                ));
            }
            Err(e) => return Err(e),
        }
    }
    tx.commit().await?;
    tracing::info!("TR CSV import complete: {} accounts processed", saved.len());
    Ok(saved)
}

/// importTransactionsCsv: the triggering account must be the member's (a spoofed id is a 404).
pub async fn import_transactions_csv(
    state: &AppState,
    account_id: i64,
    csv: &str,
    member_id: i64,
) -> AppResult<ImportResult> {
    let mut tx = state.db.begin().await?;
    accounts::get_or_throw(&mut tx, account_id, member_id).await?;
    let result = import_transactions(state, &mut tx.as_handle(), csv, member_id).await?;
    tx.commit().await?;
    Ok(result)
}

/// RFC 4180 fields, trimmed; a doubled quote inside quotes is a literal quote.
fn parse_csv_line(line: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                current.push('"');
                chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if c == ',' && !in_quotes {
            result.push(java_trim(&current).to_owned());
            current.clear();
        } else {
            current.push(c);
        }
    }
    result.push(java_trim(&current).to_owned());
    result
}

/// OpenFigiIsinConverter.isTrCryptoIsin: XF000, letters, then digits.
fn is_tr_crypto_isin(isin: &str) -> bool {
    let upper = java_trim(isin).to_uppercase();
    let Some(rest) = upper.strip_prefix(TR_CRYPTO_ISIN_PREFIX) else {
        return false;
    };
    let letters = rest.chars().take_while(char::is_ascii_uppercase).count();
    let digits = &rest[letters..];
    letters > 0 && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

fn is_crypto_trading_row(
    account_type: &str,
    isin: &str,
    stock_name: &str,
    crypto_asset_names: &HashSet<String>,
) -> bool {
    if account_type.eq_ignore_ascii_case("CRYPTO")
        || account_type.eq_ignore_ascii_case("CRYPTO_WALLET")
    {
        return true;
    }
    if !isin.trim().is_empty() {
        // An explicit ISIN is authoritative: a crypto ETF/ETC carries a market ISIN.
        return is_tr_crypto_isin(isin);
    }
    !stock_name.trim().is_empty()
        && crypto_asset_names.contains(&java_trim(stock_name).to_lowercase())
}

struct ValidatedRow {
    parts: Vec<String>,
    date: NaiveDate,
    amount: Decimal,
}

// Reject rows before binding any ids. Even a lookup can fail if a discarded
// row contains a value that PostgreSQL cannot represent as text.
fn validated_row(
    line: &str,
    currency_column: Option<usize>,
    non_eur: &mut i32,
) -> Option<ValidatedRow> {
    let parts = parse_csv_line(java_trim(line));
    // A blank id would collide on "_cash"/"_inv" with every other blank one.
    if parts.len() < 19 || parts[18].trim().is_empty() {
        return None;
    }
    let row_type = &parts[4];
    if row_type.eq_ignore_ascii_case("TRANSFER_IN") || row_type.eq_ignore_ascii_case("TRANSFER_OUT")
    {
        return None;
    }
    // Every amount is stored as EUR. original_currency only names what a card
    // payment abroad was charged in.
    if let Some(currency) = currency_column.and_then(|c| parts.get(c))
        && !currency.trim().is_empty()
        && !currency.eq_ignore_ascii_case("EUR")
    {
        *non_eur += 1;
        return None;
    }
    let amount = big_decimal(&parts[10].replace(',', "."))?;
    let date_part: String = parts[1].chars().take(10).collect();
    if date_part.len() != 10 {
        return None;
    }
    let date = NaiveDate::parse_from_str(&date_part, "%Y-%m-%d").ok()?;
    Some(ValidatedRow {
        parts,
        date,
        amount,
    })
}

#[allow(clippy::too_many_arguments)]
fn leg(
    account_id: i64,
    date: NaiveDate,
    amount: Decimal,
    description: &str,
    row_type: &str,
    category: &str,
    category_id: Option<i64>,
    external_id: String,
) -> NewTransaction {
    let mut tx = NewTransaction::new(account_id, date, description, amount);
    tx.merchant_label = Some(description.to_owned());
    tx.kind = Some(row_type.to_owned());
    tx.category = Some(category.to_owned());
    tx.category_id = category_id;
    tx.tx_type = Some(if amount < Decimal::ZERO {
        TransactionType::Withdrawal
    } else {
        TransactionType::Deposit
    });
    tx.external_id = Some(external_id);
    tx.native_currency = "EUR".to_owned();
    tx
}

/// The account a kind of leg belongs to.
#[derive(Clone, Copy)]
struct Destination {
    account_id: i64,
    /// Converted by the member: its legs are written nowhere, rather than on the account that
    /// would stand in for it were it missing.
    kept_by_hand: bool,
}

impl Destination {
    fn synced(self) -> Option<i64> {
        (!self.kept_by_hand).then_some(self.account_id)
    }
}

/// The parsing and insertion shared by the manual upload and the sync, in the caller's
/// transaction. TRADING rows: a cash leg on TR Cash and its mirror on the PEA, the securities or
/// the crypto account, both booked under the `investissement` transfer category so trades do not
/// count as spending or income and show as investment contributions/withdrawals. Other rows: one
/// uncategorized leg on TR Cash. TRANSFER_IN/OUT are covered by the TRADING legs. An account the
/// member keeps by hand receives no leg, nor does another in its place; the others still get theirs.
pub async fn import_transactions(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    csv: &str,
    member_id: i64,
) -> AppResult<ImportResult> {
    let member_accounts = accounts::find_all_by_member(&mut *conn, member_id).await?;
    let of_provider = |a: &&Account| a.provider.as_deref() == Some(PROVIDER);
    let first_of = |t: AccountType| {
        member_accounts
            .iter()
            .filter(of_provider)
            .find(|a| a.account_type == t)
    };
    let destination = |external_id: &str, synced: Option<&Account>| {
        let has_id = |a: &&Account| a.external_account_id.as_deref() == Some(external_id);
        // Found by its id: the conversion changed the type, and maybe the provider.
        let kept = member_accounts
            .iter()
            .find(|a| has_id(a) && a.is_kept_by_hand());
        kept.or(synced).map(|a| Destination {
            account_id: a.id,
            kept_by_hand: a.is_kept_by_hand(),
        })
    };
    let tr_cash = destination(EXTERNAL_ID_CASH, first_of(AccountType::Checking));
    if tr_cash.is_none() {
        tracing::warn!(
            "TR CSV Import: No CHECKING account (TR Cash) found for member {member_id}. Create TR accounts first by syncing or importing the accounts CSV."
        );
        return Ok(ImportResult::default());
    }
    let canonical_pea = member_accounts.iter().filter(of_provider).find(|a| {
        a.account_type == AccountType::Pea
            && a.external_account_id.as_deref() == Some(EXTERNAL_ID_PEA)
    });
    let tr_pea = destination(
        EXTERNAL_ID_PEA,
        canonical_pea.or_else(|| first_of(AccountType::Pea)),
    );
    let tr_titres = destination(EXTERNAL_ID_SECURITIES, first_of(AccountType::CompteTitres));
    let tr_crypto = destination(EXTERNAL_ID_CRYPTO, first_of(AccountType::Crypto));
    // Those kept by hand too: the legs they already hold must not be written elsewhere.
    let account_ids: Vec<_> = [tr_cash, tr_pea, tr_titres, tr_crypto]
        .into_iter()
        .flatten()
        .map(|d| d.account_id)
        .collect();

    let mut crypto_asset_names = HashSet::new();
    if let Some(crypto) = tr_crypto {
        for holding in holdings::find_by_account(&mut *conn, crypto.account_id).await? {
            if let Some(name) = holding.name.as_deref().filter(|n| !n.trim().is_empty()) {
                crypto_asset_names.insert(java_trim(name).to_lowercase());
            }
            if !holding.ticker.trim().is_empty() {
                crypto_asset_names.insert(java_trim(&holding.ticker).to_lowercase());
            }
        }
    }

    let now = state.clock.now();
    let by_slug = categorize::categories_by_slug_on(&mut *conn, member_id, now).await?;
    let transfer_category = by_slug
        .get("investissement")
        .filter(|c| c.kind == CategoryKind::Transfer)
        .map(|c| c.id);
    if transfer_category.is_none() {
        tracing::warn!(
            "TR CSV Import: active 'investissement' (TRANSFER) category not found for member {member_id}; trading legs left uncategorized and may skew cashflow."
        );
    }

    let mut result = ImportResult::default();
    let mut currency_column: Option<usize> = None;
    let mut isin_column: Option<usize> = None;
    let mut input = lines(csv).peekable();
    while input.next_if(|line| java_trim(line).is_empty()).is_some() {}
    if let Some(header) = input.next_if(|line| line.to_lowercase().contains("datetime")) {
        let headers = parse_csv_line(&java_trim(header).to_lowercase());
        currency_column = headers.iter().position(|h| h == "currency");
        isin_column = headers.iter().position(|h| h == "isin");
        if currency_column.is_none() {
            tracing::warn!("TR CSV import: no currency column in the header, amounts read as EUR");
        }
    }
    // Match both legs only within the member's accounts. A preceding leg in this chunk
    // must count as stored immediately, before the next database flush.
    loop {
        let chunk: Vec<_> = input
            .by_ref()
            .filter_map(|line| validated_row(line, currency_column, &mut result.non_eur))
            .take(256)
            .collect();
        if chunk.is_empty() {
            break;
        }
        let ids: Vec<_> = chunk
            .iter()
            .flat_map(|row| {
                let id = &row.parts[18];
                [format!("{id}_cash"), format!("{id}_inv")]
            })
            .collect();
        let mut known: HashMap<i64, HashSet<String>> = HashMap::new();
        let stored =
            transactions::stored_leg_keys(&mut *conn, member_id, &account_ids, &ids).await?;
        for (account_id, external_id) in stored {
            known.entry(account_id).or_default().insert(external_id);
        }
        let mut pending = Vec::new();
        for ValidatedRow {
            parts,
            date,
            amount,
        } in chunk
        {
            let account_type = &parts[2];
            let category = &parts[3];
            let row_type = &parts[4];
            let isin = isin_column
                .and_then(|c| parts.get(c))
                .map_or("", String::as_str);
            let stock_name = &parts[6];
            let description = &parts[17];
            let external_id = &parts[18];

            let mut final_description = if description.trim().is_empty() {
                row_type.clone()
            } else {
                description.clone()
            };
            if row_type.eq_ignore_ascii_case("BUY") || row_type.eq_ignore_ascii_case("SELL") {
                final_description = if stock_name.trim().is_empty() {
                    row_type.clone()
                } else {
                    format!("{row_type} {stock_name}")
                };
            }
            let is_trading = category.eq_ignore_ascii_case("TRADING");

            let cash_id = format!("{external_id}_cash");
            let cash_target = tr_cash
                .and_then(Destination::synced)
                .filter(|id| known.entry(*id).or_default().insert(cash_id.clone()));
            let cash_skipped = cash_target.is_none();
            if let Some(cash_target) = cash_target {
                let cash_leg = leg(
                    cash_target,
                    date,
                    amount,
                    &final_description,
                    row_type,
                    category,
                    if is_trading { transfer_category } else { None },
                    cash_id,
                );
                pending.push(cash_leg);
                result.inserted += 1;
            }

            if !is_trading {
                if cash_skipped {
                    result.skipped += 1;
                }
                continue;
            }
            let target = if account_type.eq_ignore_ascii_case("PEA") {
                tr_pea
            } else if is_crypto_trading_row(account_type, isin, stock_name, &crypto_asset_names) {
                tr_crypto.or(tr_titres)
            } else {
                tr_titres
            };
            let Some(target) = target.and_then(Destination::synced) else {
                if cash_skipped {
                    result.skipped += 1;
                }
                continue;
            };
            let inv_id = format!("{external_id}_inv");
            // A historical crypto leg may already live on TR Titres from before TR Crypto existed.
            let on_titres = tr_crypto.is_some_and(|d| d.account_id == target)
                && tr_titres
                    .and_then(|d| known.get(&d.account_id))
                    .is_some_and(|ids| ids.contains(&inv_id));
            if !on_titres && known.entry(target).or_default().insert(inv_id.clone()) {
                // The mirror of the cash leg: a buy enters the investments as a positive DEPOSIT.
                let inv_leg = leg(
                    target,
                    date,
                    -amount,
                    &final_description,
                    row_type,
                    category,
                    transfer_category,
                    inv_id,
                );
                pending.push(inv_leg);
                result.inserted += 1;
            } else if cash_skipped {
                result.skipped += 1;
            }
        }
        transactions::insert_batch(conn, &pending, now).await?;
    }
    if result.non_eur > 0 {
        tracing::warn!("TR CSV import: {} rows not in EUR left out", result.non_eur);
    }
    tracing::info!(
        "TR CSV import complete: {} inserted, {} skipped (already present)",
        result.inserted,
        result.skipped
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_fields_follow_rfc_4180() {
        assert_eq!(
            parse_csv_line(r#"a, "b,c" ,"d""e""#),
            vec!["a", "b,c", "d\"e"]
        );
    }

    #[test]
    fn native_crypto_isins_only() {
        assert!(is_tr_crypto_isin("XF000BTC0017"));
        assert!(!is_tr_crypto_isin("XF0000017"));
        assert!(!is_tr_crypto_isin("DE000A27Z304"));
    }

    #[test]
    fn external_ids_collapse_runs_of_other_characters() {
        assert_eq!(
            csv_external_id("PEA  Trade-Républic"),
            "tr_csv_pea_trade_r_public"
        );
    }

    #[test]
    fn lines_split_on_every_line_break() {
        assert_eq!(
            lines("a\r\nb\rc\n\nd").collect::<Vec<_>>(),
            vec!["a", "b", "c", "", "d"]
        );
    }
}
