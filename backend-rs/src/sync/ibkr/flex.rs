//! IbkrFlexClient: the two-step Flex Web Service flow (SendRequest, then GetStatement polled
//! until the statement is generated) and the Open Positions parser.

use std::str::FromStr;
use std::time::Duration;

use axum::http::header::USER_AGENT;
use chrono::{Datelike, Days, NaiveDate, Weekday};
use rust_decimal::Decimal;

use super::xml::{self, Element};
use super::{session_expired, sync_error};
use crate::AppState;
use crate::error::{AppError, AppResult};
use crate::ledger::sync_values::{java_is_blank, java_trim};
use crate::native_sidecars::common::{ReadBodyError, read_capped_text};

const VERSION: &str = "3";
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
/// How many times GetStatement is polled while IBKR is still generating the report.
const MAX_POLLS: u32 = 8;
/// Base wait between polls; IBKR needs a few seconds and rate-limits to about one request a second.
const POLL_INTERVAL: Duration = Duration::from_secs(3);
/// The longest fd/td range IBKR accepts in one request is 366 days; a year is asked at a time.
const WINDOW_DAYS: u64 = 365;
/// Too many requests from this token (about ten a minute); the trade history takes several.
const RATE_LIMITED: &str = "1018";
const MAX_RATE_LIMIT_RETRIES: u32 = 3;
/// Pause between two dated requests, to stay under the rate limit.
pub const WINDOW_PAUSE: Duration = Duration::from_secs(3);
const RATE_LIMIT_WAIT: Duration = Duration::from_secs(10);
/// "Token has expired." (1012) and "Token is invalid." (1015): only a new token helps.
const TOKEN_REFUSED: [&str; 2] = ["1012", "1015"];

/// One open position as IBKR reports it; amounts in the security's native currency, which
/// fx_rate_to_base converts to the account's IBKR base currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IbkrPosition {
    pub account_id: Option<String>,
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub description: Option<String>,
    pub currency: Option<String>,
    pub asset_category: Option<String>,
    /// "SUMMARY" or "LOT".
    pub level_of_detail: Option<String>,
    pub position: Option<Decimal>,
    pub mark_price: Option<Decimal>,
    pub cost_basis_price: Option<Decimal>,
    pub fx_rate_to_base: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IbkrAccountData {
    pub account_id: String,
    pub positions: Vec<IbkrPosition>,
    /// From the optional AccountInformation section; None when the query does not enable it.
    pub base_currency: Option<String>,
    /// AccountInformation's dateOpened: where the trade history starts.
    pub date_opened: Option<NaiveDate>,
    /// Whether the query carries the Trades section, so the trade history can be fetched.
    pub reports_trades: bool,
    /// The FlexStatement's toDate: the day the positions describe, so the day the trade history
    /// must be fetched through for the two to match.
    pub statement_date: Option<NaiveDate>,
    /// The Cash Report's base-currency summary (`endingCash` of the `BASE_SUMMARY` row): the
    /// account's cash in every currency, in the base currency. None when the query does not
    /// carry the section.
    pub cash: Option<Decimal>,
}

/// One executed purchase or sale. Amounts are in the trade currency, which fx_rate_to_base
/// converts to the account's IBKR base currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IbkrTrade {
    pub trade_id: String,
    pub account_id: String,
    pub trade_date: NaiveDate,
    pub is_buy: bool,
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub description: Option<String>,
    pub currency: Option<String>,
    pub asset_category: Option<String>,
    /// Always positive; the side says which way the shares moved.
    pub quantity: Decimal,
    pub trade_price: Option<Decimal>,
    /// IBKR's commission, as the positive amount paid, in commission_currency.
    pub commission: Option<Decimal>,
    pub commission_currency: Option<String>,
    /// What the trade moved in cash, commission included: negative for a purchase.
    pub net_cash: Option<Decimal>,
    pub fx_rate_to_base: Option<Decimal>,
}

/// Runs the Open Positions Flex Query and returns the positions grouped by IBKR account.
pub async fn fetch_open_positions(
    state: &AppState,
    token: &str,
    query_id: &str,
) -> AppResult<Vec<IbkrAccountData>> {
    let base = state.config.sync_url("ibkr-flex");
    let reference_code = send_request(state, base, token, query_id, None).await?;
    let statement = poll_statement(state, base, token, &reference_code).await?;
    parse_open_positions(&statement)
}

/// Runs the same query over `from..=to` with the fd/td override, one request per window of at
/// most a year (IBKR refuses longer ranges), and returns every reported trade.
pub async fn fetch_trades(
    state: &AppState,
    token: &str,
    query_id: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> AppResult<IbkrTrades> {
    let base = state.config.sync_url("ibkr-flex");
    let mut trades = IbkrTrades::default();
    for (index, (start, end)) in windows(from, to).into_iter().enumerate() {
        if index > 0 {
            tokio::time::sleep(WINDOW_PAUSE).await;
        }
        // Any error fails the whole history, 1003 ("Statement is not available") included: a
        // window is never taken as empty, which would lose its trades for good.
        let reference_code = send_request(state, base, token, query_id, Some((start, end))).await?;
        let statement = poll_statement(state, base, token, &reference_code).await?;
        let parsed = parse_trades(&statement)?;
        trades.executions.extend(parsed.executions);
        trades.cancelled.extend(parsed.cancelled);
        trades.cash_days.extend(parsed.cash_days);
    }
    Ok(trades)
}

/// `from..=to` cut into consecutive windows of at most WINDOW_DAYS days, oldest first. No window
/// ends on a Saturday: IBKR answers 1003 ("Statement is not available") to any range whose `td`
/// is a Saturday, whatever the query (checked live on 2026-12-03; a Sunday, a holiday or a
/// Saturday `fd` answer). The window ends the Friday before; a lone Saturday, which has no
/// trade, is not asked.
fn windows(from: NaiveDate, to: NaiveDate) -> Vec<(NaiveDate, NaiveDate)> {
    let mut windows = Vec::new();
    let mut start = from;
    while start <= to {
        let mut end = (start + Days::new(WINDOW_DAYS - 1)).min(to);
        if end.weekday() == Weekday::Sat {
            if end == start {
                start = end + Days::new(1);
                continue;
            }
            end = end - Days::new(1);
        }
        windows.push((start, end));
        start = end + Days::new(1);
    }
    windows
}

async fn send_request(
    state: &AppState,
    base: &str,
    token: &str,
    query_id: &str,
    range: Option<(NaiveDate, NaiveDate)>,
) -> AppResult<String> {
    let mut url = format!(
        "{base}/SendRequest?t={}&q={}&v={VERSION}",
        url_encode(token),
        url_encode(query_id)
    );
    if let Some((from, to)) = range {
        url.push_str(&format!(
            "&fd={}&td={}",
            from.format("%Y%m%d"),
            to.format("%Y%m%d")
        ));
    }
    let mut attempt = 0;
    let root = loop {
        let root = parse(&get(state, &url).await?)?;
        let code = child_text(&root, "ErrorCode");
        // Only the background history waits: the positions answer a page that is waiting.
        if range.is_some()
            && code.as_deref() == Some(RATE_LIMITED)
            && attempt < MAX_RATE_LIMIT_RETRIES
        {
            attempt += 1;
            tracing::info!(
                "IBKR Flex answered {}, waiting {}s",
                code.as_deref().unwrap_or_default(),
                (RATE_LIMIT_WAIT * attempt).as_secs()
            );
            tokio::time::sleep(RATE_LIMIT_WAIT * attempt).await;
            continue;
        }
        break root;
    };
    let status = child_text(&root, "Status");
    if status
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("Success"))
    {
        let reference_code = child_text(&root, "ReferenceCode")
            .filter(|code| !java_is_blank(code))
            .ok_or_else(|| {
                sync_error("IBKR did not return a reference code. Check your token and query id.")
            })?;
        tracing::info!("IBKR Flex SendRequest OK");
        return Ok(reference_code);
    }
    Err(fail_from_error(
        &root,
        &format!(
            "IBKR rejected the Flex request (root={}, status={})",
            root.name,
            status.as_deref().unwrap_or("null")
        ),
    ))
}

async fn poll_statement(
    state: &AppState,
    base: &str,
    token: &str,
    reference_code: &str,
) -> AppResult<String> {
    let url = format!(
        "{base}/GetStatement?t={}&q={}&v={VERSION}",
        url_encode(token),
        url_encode(reference_code)
    );
    for attempt in 0..MAX_POLLS {
        let body = get(state, &url).await?;
        let root = parse(&body)?;
        if root.name == "FlexQueryResponse" {
            return Ok(body);
        }
        if is_generation_in_progress(&root) {
            tracing::info!(
                "IBKR statement not ready yet (attempt {}/{MAX_POLLS}), waiting {}s",
                attempt + 1,
                POLL_INTERVAL.as_secs()
            );
            tokio::time::sleep(POLL_INTERVAL * (1 + attempt / 2)).await;
            continue;
        }
        let status = child_text(&root, "Status");
        return Err(fail_from_error(
            &root,
            &format!(
                "IBKR could not deliver the statement (root={}, status={})",
                root.name,
                status.as_deref().unwrap_or("null")
            ),
        ));
    }
    Err(sync_error(format!(
        "IBKR statement was still generating after {MAX_POLLS} attempts. Please try again in a minute."
    )))
}

/// IBKR signals a statement still being generated with error code 1019; the message is matched
/// too so a renumbered code does not turn a transient wait into a hard failure.
fn is_generation_in_progress(root: &Element) -> bool {
    if child_text(root, "ErrorCode").as_deref() == Some("1019") {
        return true;
    }
    child_text(root, "ErrorMessage").is_some_and(|message| {
        let lower = message.to_lowercase();
        lower.contains("in progress") || lower.contains("try again") || lower.contains("generat")
    })
}

fn fail_from_error(root: &Element, context: &str) -> AppError {
    let code = child_text(root, "ErrorCode");
    let message = child_text(root, "ErrorMessage");
    tracing::error!(
        "IBKR Flex error (code={}, message={})",
        code.as_deref().unwrap_or("null"),
        message.as_deref().unwrap_or("null")
    );
    let token_refused = code.as_deref().is_some_and(|c| TOKEN_REFUSED.contains(&c));
    let detail = message.as_deref().unwrap_or(context);
    let suffix = code.map(|c| format!(" (code {c})")).unwrap_or_default();
    let detail = format!("Interactive Brokers: {detail}{suffix}");
    if token_refused {
        return session_expired(detail);
    }
    sync_error(detail)
}

async fn get(state: &AppState, url: &str) -> AppResult<String> {
    let unreachable = |error: reqwest::Error| {
        let reason = if error.is_timeout() {
            "request timed out".to_owned()
        } else {
            // without_url: the URL carries the Flex token.
            error.without_url().to_string()
        };
        sync_error(format!("Unable to reach Interactive Brokers: {reason}"))
    };
    let response = state
        .http
        .get(url)
        .timeout(TIMEOUT)
        .header(USER_AGENT, "picsou-finance")
        .send()
        .await
        .map_err(unreachable)?;
    let status = response.status();
    if status.as_u16() >= 400 {
        return Err(sync_error(format!(
            "Interactive Brokers returned HTTP {}. Please check your token and try again.",
            status.as_u16()
        )));
    }
    let body = read_capped_text(response, MAX_RESPONSE_BYTES)
        .await
        .map_err(|e| match e {
            ReadBodyError::Transport(err) => unreachable(err),
            ReadBodyError::TooLarge { limit } => {
                tracing::error!("IBKR Flex response exceeded {limit} bytes");
                sync_error("Interactive Brokers returned an unexpected (non-XML) response.")
            }
        })?;
    if java_is_blank(&body) {
        return Err(sync_error(
            "Interactive Brokers returned an empty response. Please try again.",
        ));
    }
    Ok(body)
}

fn parse(body: &str) -> AppResult<Element> {
    xml::parse(body).map_err(|_| {
        // The length only: a statement carries the member's positions and account ids.
        tracing::error!(
            "Failed to parse IBKR Flex response as XML ({} chars)",
            body.encode_utf16().count()
        );
        sync_error("Interactive Brokers returned an unexpected (non-XML) response.")
    })
}

/// The trimmed text of the first descendant with that tag.
fn child_text(parent: &Element, tag: &str) -> Option<String> {
    parent
        .descendants(tag)
        .first()
        .map(|element| java_trim(&element.text_content()).to_owned())
}

fn attr(element: &Element, name: &str) -> Option<String> {
    element.attribute(name).map(|v| java_trim(v).to_owned())
}

fn non_blank(element: &Element, name: &str) -> Option<String> {
    attr(element, name).filter(|v| !java_is_blank(v))
}

/// A numeric attribute; absent, blank or unparseable is None.
fn decimal(element: &Element, name: &str) -> Option<Decimal> {
    let raw = attr(element, name).filter(|v| !java_is_blank(v))?;
    let parsed = parse_big_decimal(&raw);
    if parsed.is_none() {
        tracing::warn!("IBKR position: non-numeric {name}='{raw}', treating as null");
    }
    parsed
}

/// new BigDecimal(String): an optional sign, digits with an optional point, an optional exponent.
fn parse_big_decimal(raw: &str) -> Option<Decimal> {
    let (mantissa, exponent) = match raw.find(['e', 'E']) {
        Some(at) => (&raw[..at], Some(&raw[at + 1..])),
        None => (raw, None),
    };
    let unsigned = mantissa.strip_prefix(['+', '-']).unwrap_or(mantissa);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digits_only = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty()) || !digits_only(whole) || !digits_only(fraction) {
        return None;
    }
    let mut normalized = String::with_capacity(mantissa.len() + 1);
    if mantissa.starts_with('-') {
        normalized.push('-');
    }
    normalized.push_str(if whole.is_empty() { "0" } else { whole });
    if !fraction.is_empty() {
        normalized.push('.');
        normalized.push_str(fraction);
    }
    let value = Decimal::from_str_exact(&normalized).ok()?;
    match exponent {
        None => Some(value),
        Some(exponent) => {
            let unsigned = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
            if unsigned.is_empty() || !digits_only(unsigned) {
                return None;
            }
            let shift = i64::from_str(exponent.strip_prefix('+').unwrap_or(exponent)).ok()?;
            let scale = i64::from(value.scale()).checked_sub(shift)?;
            if scale >= 0 {
                let mut shifted = value;
                shifted.set_scale(u32::try_from(scale).ok()?).ok()?;
                Some(shifted)
            } else {
                let factor = Decimal::try_from_i128_with_scale(
                    10_i128.checked_pow(u32::try_from(scale.checked_neg()?).ok()?)?,
                    0,
                )
                .ok()?;
                let mut unscaled = value;
                unscaled.set_scale(0).ok()?;
                unscaled.checked_mul(factor)
            }
        }
    }
}

/// URLEncoder.encode(s, UTF_8): form encoding, space as +.
fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The OpenPosition rows of a FlexQueryResponse grouped by account, in document order. Accounts
/// come from the FlexStatement elements too, so a fully liquidated account is still returned
/// (with no position) and its stale holdings get purged.
pub fn parse_open_positions(statement: &str) -> AppResult<Vec<IbkrAccountData>> {
    let root = parse(statement)?;
    let base_currencies: Vec<(String, String)> = root
        .self_and_descendants("AccountInformation")
        .into_iter()
        .filter_map(|info| Some((non_blank(info, "accountId")?, non_blank(info, "currency")?)))
        .collect();
    let opened_dates: Vec<(String, NaiveDate)> = root
        .self_and_descendants("AccountInformation")
        .into_iter()
        .filter_map(|info| Some((non_blank(info, "accountId")?, date(info, "dateOpened")?)))
        .collect();
    let statement_dates: Vec<(String, NaiveDate)> = root
        .self_and_descendants("FlexStatement")
        .into_iter()
        .filter_map(|statement| {
            Some((
                non_blank(statement, "accountId")?,
                date(statement, "toDate")?,
            ))
        })
        .collect();
    let cash: Vec<(String, Decimal)> = root
        .self_and_descendants("FlexStatement")
        .into_iter()
        .filter_map(|statement| {
            // With "Breakout by Day" the section has one summary per day: the latest is today's.
            let summary = statement
                .descendants("CashReportCurrency")
                .into_iter()
                .filter(|row| {
                    attr(row, "currency").is_some_and(|c| c.eq_ignore_ascii_case("BASE_SUMMARY"))
                })
                .max_by_key(|row| date(row, "toDate"))?;
            Some((
                non_blank(statement, "accountId")?,
                decimal(summary, "endingCash")?,
            ))
        })
        .collect();
    // A query with the Trades section reports <Trades/> even on a day without any.
    let with_trades: Vec<String> = root
        .self_and_descendants("FlexStatement")
        .into_iter()
        .filter(|statement| !statement.descendants("Trades").is_empty())
        .filter_map(|statement| non_blank(statement, "accountId"))
        .collect();

    let mut accounts: Vec<(String, Vec<IbkrPosition>)> = Vec::new();
    // A row without its own accountId (the column is optional on the query) belongs to the
    // statement it sits in, which always names its account. Each row is paired with that account
    // once, statement by statement; rows outside any named statement keep no owner.
    let mut rows: Vec<(&Element, Option<String>)> = Vec::new();
    for statement in root.self_and_descendants("FlexStatement") {
        let owner = non_blank(statement, "accountId");
        for row in statement.descendants("OpenPosition") {
            rows.push((row, owner.clone()));
        }
        let Some(account_id) = owner else {
            continue;
        };
        if accounts.iter().any(|(id, _)| *id == account_id) {
            // One section per day of a multi-day query: merging them would multiply every
            // quantity by the number of days.
            return Err(sync_error(format!(
                "The Flex statement contains several sections for account {account_id} — set the \
                 Flex Query period to 'Last Business Day' (and disable any day-by-day breakout) so \
                 positions are a single snapshot."
            )));
        }
        accounts.push((account_id, Vec::new()));
    }

    if rows.is_empty() {
        // A bare OpenPositions document, without FlexStatement around its rows.
        rows = root
            .self_and_descendants("OpenPosition")
            .into_iter()
            .map(|row| (row, None))
            .collect();
    }
    for (row, owner) in &rows {
        let position = IbkrPosition {
            account_id: non_blank(row, "accountId").or_else(|| owner.clone()),
            isin: non_blank(row, "isin"),
            symbol: non_blank(row, "symbol"),
            description: non_blank(row, "description"),
            currency: non_blank(row, "currency"),
            asset_category: non_blank(row, "assetCategory"),
            level_of_detail: non_blank(row, "levelOfDetail"),
            position: decimal(row, "position"),
            mark_price: decimal(row, "markPrice"),
            cost_basis_price: decimal(row, "costBasisPrice"),
            fx_rate_to_base: decimal(row, "fxRateToBase"),
        };
        let key = position.account_id.clone().unwrap_or_default();
        match accounts.iter_mut().find(|(id, _)| *id == key) {
            Some((_, positions)) => positions.push(position),
            None => accounts.push((key, vec![position])),
        }
    }

    let result: Vec<IbkrAccountData> = accounts
        .into_iter()
        .map(|(account_id, positions)| {
            let base_currency = base_currencies
                .iter()
                .rev()
                .find(|(id, _)| *id == account_id)
                .map(|(_, currency)| currency.clone());
            let date_opened = opened_dates
                .iter()
                .rev()
                .find(|(id, _)| *id == account_id)
                .map(|(_, date)| *date);
            let reports_trades = with_trades.contains(&account_id);
            let statement_date = statement_dates
                .iter()
                .find(|(id, _)| *id == account_id)
                .map(|(_, date)| *date);
            let cash = cash
                .iter()
                .find(|(id, _)| *id == account_id)
                .map(|(_, amount)| *amount);
            IbkrAccountData {
                account_id,
                positions,
                base_currency,
                date_opened,
                reports_trades,
                statement_date,
                cash,
            }
        })
        .collect();
    tracing::info!(
        "IBKR Flex parsed {} open positions across {} account(s)",
        rows.len(),
        result.len()
    );
    Ok(result)
}

/// The trades of a statement: the executions, the ids of the executions IBKR cancelled, and the
/// cash of each day when the Cash Report is broken out by day.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IbkrTrades {
    pub executions: Vec<IbkrTrade>,
    /// origTradeID of every cancellation row ("BUY (Ca.)"): the execution it reverses.
    pub cancelled: Vec<String>,
    /// The Cash Report's base-currency summary of each day, when the section is broken out by day.
    pub cash_days: Vec<IbkrCashDay>,
}

/// An account's cash at the end of one day, every currency in the base currency: the
/// `endingCash` of a Cash Report `BASE_SUMMARY` row covering that day alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IbkrCashDay {
    pub account_id: String,
    pub date: NaiveDate,
    pub cash: Decimal,
}

/// The executed purchases and sales of a statement, in document order. Order and summary rows
/// (another levelOfDetail than EXECUTION) and rows missing an id, a date or a quantity are left
/// out; a cancellation ("BUY (Ca.)", "SELL (Ca.)") names the execution it reverses, which the
/// caller drops. A correction is a cancellation followed by a new execution.
pub fn parse_trades(statement: &str) -> AppResult<IbkrTrades> {
    let root = parse(statement)?;
    let mut trades = Vec::new();
    let mut cancelled = Vec::new();
    for row in root.self_and_descendants("Trade") {
        if non_blank(row, "levelOfDetail")
            .is_some_and(|level| !level.eq_ignore_ascii_case("EXECUTION"))
        {
            continue;
        }
        let side = non_blank(row, "buySell").unwrap_or_default();
        if side.to_uppercase().contains("(CA.)") {
            match non_blank(row, "origTradeID") {
                Some(original) => cancelled.push(original),
                None => tracing::warn!(
                    "IBKR: a cancelled trade has no origTradeID; enable the 'Orig Trade ID' \
                     column on the Flex Query so the cancelled execution is not imported"
                ),
            }
            continue;
        }
        let is_buy = match Some(side.as_str()).filter(|s| !s.is_empty()) {
            Some(side) if side.eq_ignore_ascii_case("BUY") => true,
            Some(side) if side.eq_ignore_ascii_case("SELL") => false,
            other => {
                tracing::warn!(
                    "IBKR: skipping trade with buySell '{}'",
                    other.unwrap_or("null")
                );
                continue;
            }
        };
        let (Some(trade_id), Some(account_id), Some(trade_date), Some(quantity)) = (
            non_blank(row, "tradeID"),
            non_blank(row, "accountId"),
            date(row, "tradeDate"),
            decimal(row, "quantity").filter(|q| !q.is_zero()),
        ) else {
            tracing::warn!("IBKR: skipping trade without id, account, date or quantity");
            continue;
        };
        trades.push(IbkrTrade {
            trade_id,
            account_id,
            trade_date,
            is_buy,
            isin: non_blank(row, "isin"),
            symbol: non_blank(row, "symbol"),
            description: non_blank(row, "description"),
            currency: non_blank(row, "currency"),
            asset_category: non_blank(row, "assetCategory"),
            quantity: quantity.abs(),
            trade_price: decimal(row, "tradePrice"),
            commission: decimal(row, "ibCommission").map(|c| c.abs()),
            commission_currency: non_blank(row, "ibCommissionCurrency"),
            net_cash: decimal(row, "netCash"),
            fx_rate_to_base: decimal(row, "fxRateToBase"),
        });
    }
    Ok(IbkrTrades {
        executions: trades,
        cancelled,
        cash_days: cash_days(&root),
    })
}

/// The day-by-day base-currency cash of a dated statement. A summary covering several days (the
/// Cash Report without "Breakout by Day") gives one figure for the whole range, which cannot be
/// spread over its days: it is left out, with a warning.
fn cash_days(root: &Element) -> Vec<IbkrCashDay> {
    let mut days = Vec::new();
    let mut ranges = 0usize;
    for statement in root.self_and_descendants("FlexStatement") {
        let owner = non_blank(statement, "accountId");
        for row in statement.descendants("CashReportCurrency") {
            if !attr(row, "currency").is_some_and(|c| c.eq_ignore_ascii_case("BASE_SUMMARY")) {
                continue;
            }
            let (Some(from), Some(to), Some(cash)) = (
                date(row, "fromDate"),
                date(row, "toDate"),
                decimal(row, "endingCash"),
            ) else {
                continue;
            };
            if from != to {
                ranges += 1;
                continue;
            }
            let Some(account_id) = non_blank(row, "accountId").or_else(|| owner.clone()) else {
                continue;
            };
            days.push(IbkrCashDay {
                account_id,
                date: to,
                cash,
            });
        }
    }
    if ranges > 0 {
        tracing::warn!(
            "IBKR: the Cash Report covers {ranges} range(s) in one figure; enable its 'Breakout \
             by Day' option to draw the cash in the history"
        );
    }
    days
}

/// A Flex date: yyyyMMdd (IBKR's default) or yyyy-MM-dd; a time after ';' is ignored. The
/// day-first and month-first formats are ambiguous and read as absent.
fn date(element: &Element, name: &str) -> Option<NaiveDate> {
    let raw = attr(element, name).filter(|v| !java_is_blank(v))?;
    let day = raw.split([';', ' ', ',']).next().unwrap_or_default();
    let parsed = NaiveDate::parse_from_str(day, "%Y%m%d")
        .or_else(|_| NaiveDate::parse_from_str(day, "%Y-%m-%d"))
        .ok();
    if parsed.is_none() {
        tracing::warn!(
            "IBKR: unreadable {name}='{raw}', set the Flex Query date format to yyyyMMdd"
        );
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().expect("decimal")
    }

    /// Two SUMMARY rows and a LOT duplicate, with IBKR's own attribute names.
    const FIXTURE: &str = r#"
        <FlexQueryResponse queryName="OpenPositions" type="AF">
          <FlexStatements count="1">
            <FlexStatement accountId="U1234567" fromDate="20260101" toDate="20260718"
                           period="LastBusinessDay" whenGenerated="20260719;050000">
              <OpenPositions>
                <OpenPosition accountId="U1234567" currency="USD" fxRateToBase="0.92"
                    assetCategory="STK" symbol="AAPL" description="APPLE INC" conid="265598"
                    isin="US0378331005" position="10" markPrice="200.00"
                    costBasisPrice="150.00" costBasisMoney="1500.00" levelOfDetail="SUMMARY" />
                <OpenPosition accountId="U1234567" currency="EUR" fxRateToBase="1"
                    assetCategory="STK" symbol="IWDA" description="ISHARES CORE MSCI WORLD"
                    conid="100292928" isin="IE00B4L5Y983" position="5" markPrice="90.00"
                    costBasisPrice="80.00" costBasisMoney="400.00" levelOfDetail="SUMMARY" />
                <OpenPosition accountId="U1234567" currency="USD" fxRateToBase="0.92"
                    assetCategory="STK" symbol="AAPL" description="APPLE INC" conid="265598"
                    isin="US0378331005" position="10" markPrice="200.00"
                    costBasisPrice="150.00" levelOfDetail="LOT" />
              </OpenPositions>
            </FlexStatement>
          </FlexStatements>
        </FlexQueryResponse>"#;

    #[test]
    fn groups_positions_by_account_and_reads_every_attribute() {
        let accounts = parse_open_positions(FIXTURE).expect("parsed");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].account_id, "U1234567");
        assert_eq!(accounts[0].base_currency, None);
        let positions = &accounts[0].positions;
        assert_eq!(positions.len(), 3);
        let aapl = &positions[0];
        assert_eq!(aapl.account_id.as_deref(), Some("U1234567"));
        assert_eq!(aapl.isin.as_deref(), Some("US0378331005"));
        assert_eq!(aapl.symbol.as_deref(), Some("AAPL"));
        assert_eq!(aapl.description.as_deref(), Some("APPLE INC"));
        assert_eq!(aapl.currency.as_deref(), Some("USD"));
        assert_eq!(aapl.asset_category.as_deref(), Some("STK"));
        assert_eq!(aapl.level_of_detail.as_deref(), Some("SUMMARY"));
        assert_eq!(aapl.position, Some(d("10")));
        assert_eq!(
            aapl.mark_price.map(|p| p.to_string()),
            Some("200.00".into())
        );
        assert_eq!(aapl.cost_basis_price, Some(d("150.00")));
        assert_eq!(aapl.fx_rate_to_base, Some(d("0.92")));
        let lots = positions
            .iter()
            .filter(|p| p.level_of_detail.as_deref() == Some("LOT"))
            .count();
        assert_eq!(lots, 1);
    }

    #[test]
    fn an_emptied_account_is_still_returned() {
        let xml = r#"<FlexQueryResponse><FlexStatements count="1">
            <FlexStatement accountId="U1234567"><OpenPositions/></FlexStatement>
            </FlexStatements></FlexQueryResponse>"#;
        let accounts = parse_open_positions(xml).expect("parsed");
        assert_eq!(accounts.len(), 1);
        assert!(accounts[0].positions.is_empty());
    }

    #[test]
    fn several_sections_for_one_account_are_refused() {
        let xml = r#"<FlexQueryResponse><FlexStatements count="2">
            <FlexStatement accountId="U1234567"><OpenPositions/></FlexStatement>
            <FlexStatement accountId="U1234567"><OpenPositions/></FlexStatement>
            </FlexStatements></FlexQueryResponse>"#;
        let error = parse_open_positions(xml).expect_err("refused");
        let (_, detail) = super::super::sync_error_message(&error).expect("sync error");
        assert!(detail.contains("U1234567"), "{detail}");
        assert!(detail.contains("Last Business Day"), "{detail}");
    }

    #[test]
    fn groups_several_accounts_and_reads_short_and_sparse_rows() {
        let xml = r#"<FlexQueryResponse><FlexStatements count="1"><FlexStatement accountId="U1">
            <AccountInformation accountId="U1" currency="USD" />
            <OpenPositions>
              <OpenPosition accountId="U1" currency="USD" fxRateToBase="0.90" assetCategory="STK"
                  symbol="AAPL" isin="US0378331005" position="10" markPrice="200"
                  costBasisPrice="150" levelOfDetail="SUMMARY" />
              <OpenPosition accountId="U2" currency="EUR" assetCategory="STK"
                  symbol="SHORTY" position="-5" markPrice="12" levelOfDetail="SUMMARY" />
            </OpenPositions></FlexStatement></FlexStatements></FlexQueryResponse>"#;
        let accounts = parse_open_positions(xml).expect("parsed");
        let ids: Vec<&str> = accounts.iter().map(|a| a.account_id.as_str()).collect();
        assert_eq!(ids, ["U1", "U2"]);
        assert_eq!(accounts[0].base_currency.as_deref(), Some("USD"));
        let shorty = &accounts[1].positions[0];
        assert_eq!(shorty.position, Some(d("-5")));
        assert_eq!(shorty.isin, None);
        assert_eq!(shorty.cost_basis_price, None);
        assert_eq!(shorty.fx_rate_to_base, None);
    }

    #[test]
    fn numbers_parse_as_big_decimal_does() {
        assert_eq!(
            parse_big_decimal("200.00").map(|v| v.to_string()),
            Some("200.00".into())
        );
        assert_eq!(parse_big_decimal("+5"), Some(d("5")));
        assert_eq!(parse_big_decimal("-.5"), Some(d("-0.5")));
        assert_eq!(parse_big_decimal("1.5E2"), Some(d("150")));
        assert_eq!(parse_big_decimal("15e-1"), Some(d("1.5")));
        for bad in ["", ".", "abc", "1,5", "1e", "--1", " 1"] {
            assert_eq!(parse_big_decimal(bad), None, "{bad}");
        }
    }

    #[test]
    fn overflowing_exponents_return_none_instead_of_panicking() {
        for extreme in [
            "1e-9223372036854775808",
            "1.5e-9223372036854775807",
            "1e9223372036854775807",
            "1e29",
            "1e35",
        ] {
            assert_eq!(parse_big_decimal(extreme), None, "{extreme}");
        }
        let xml = r#"<FlexQueryResponse><FlexStatements count="1"><FlexStatement accountId="U1">
            <OpenPositions>
              <OpenPosition accountId="U1" currency="USD" assetCategory="STK"
                  symbol="AAPL" position="10" markPrice="1.5e-9223372036854775808"
                  costBasisPrice="1e29" levelOfDetail="SUMMARY" />
            </OpenPositions></FlexStatement></FlexStatements></FlexQueryResponse>"#;
        let accounts = parse_open_positions(xml).expect("parsed without panic");
        assert_eq!(accounts[0].positions[0].mark_price, None);
        assert_eq!(accounts[0].positions[0].cost_basis_price, None);
    }

    #[test]
    fn encodes_like_url_encoder() {
        assert_eq!(url_encode("a b&c=d/é*~"), "a+b%26c%3Dd%2F%C3%A9*%7E");
    }

    fn day(value: &str) -> NaiveDate {
        NaiveDate::parse_from_str(value, "%Y-%m-%d").expect("date")
    }

    #[test]
    fn a_range_is_asked_a_year_at_a_time() {
        assert_eq!(
            windows(day("2023-06-15"), day("2025-01-10")),
            vec![
                (day("2023-06-15"), day("2024-06-13")),
                (day("2024-06-14"), day("2025-01-10")),
            ]
        );
        assert_eq!(
            windows(day("2026-01-15"), day("2026-01-15")),
            vec![(day("2026-01-15"), day("2026-01-15"))]
        );
        assert!(windows(day("2026-01-16"), day("2026-01-15")).is_empty());
        // 2025-06-14 + 364 days is Saturday 2026-06-13: the window ends the Friday before.
        assert_eq!(
            windows(day("2025-06-14"), day("2026-07-01")),
            vec![
                (day("2025-06-14"), day("2026-06-12")),
                (day("2026-06-13"), day("2026-07-01")),
            ]
        );
        // Up to a Saturday: the Friday; a lone Saturday is not asked.
        assert_eq!(
            windows(day("2026-11-30"), day("2026-12-05")),
            vec![(day("2026-11-30"), day("2026-12-04"))]
        );
        assert!(windows(day("2026-12-05"), day("2026-12-05")).is_empty());
    }

    #[test]
    fn reads_the_opening_date_and_whether_the_query_reports_trades() {
        let xml = r#"<FlexQueryResponse><FlexStatements count="2">
            <FlexStatement accountId="U1" fromDate="20260114" toDate="20260114">
                <AccountInformation accountId="U1" currency="EUR"
                dateOpened="2023-06-15"/><OpenPositions/><Trades/></FlexStatement>
            <FlexStatement accountId="U2"><OpenPositions/></FlexStatement>
            </FlexStatements></FlexQueryResponse>"#;
        let accounts = parse_open_positions(xml).expect("parsed");
        assert_eq!(accounts[0].date_opened, Some(day("2023-06-15")));
        assert!(accounts[0].reports_trades);
        assert_eq!(accounts[0].statement_date, Some(day("2026-01-14")));
        assert_eq!(accounts[1].date_opened, None);
        assert!(!accounts[1].reports_trades);
        assert_eq!(accounts[1].statement_date, None);
    }

    #[test]
    fn keeps_only_executed_purchases_and_sales() {
        let xml = r#"<FlexQueryResponse><FlexStatements count="1"><FlexStatement accountId="U1">
            <Trades>
              <Trade accountId="U1" tradeID="1" tradeDate="20250303;093512" buySell="SELL"
                  quantity="-3" tradePrice="90" ibCommission="-2" netCash="268" currency="EUR"
                  assetCategory="STK" symbol="IWDA" levelOfDetail="EXECUTION"/>
              <Trade accountId="U1" tradeDate="20250303" buySell="SELL" quantity="-3"
                  levelOfDetail="ORDER"/>
              <Trade accountId="U1" tradeID="2" tradeDate="20250304" buySell="BUY (Ca.)"
                  quantity="-1" origTradeID="5"/>
              <Trade accountId="U1" tradeID="3" tradeDate="03/05/2025" buySell="BUY" quantity="1"/>
              <Trade accountId="U1" tradeID="4" tradeDate="2025-03-06" buySell="buy" quantity="1"/>
            </Trades></FlexStatement></FlexStatements></FlexQueryResponse>"#;
        let parsed = parse_trades(xml).expect("parsed");
        assert_eq!(parsed.cancelled, vec!["5".to_owned()]);
        let trades = parsed.executions;
        assert_eq!(trades.len(), 2);
        let sale = &trades[0];
        assert_eq!(sale.trade_id, "1");
        assert_eq!(sale.trade_date, day("2025-03-03"));
        assert!(!sale.is_buy);
        assert_eq!(sale.quantity, d("3"));
        assert_eq!(sale.commission, Some(d("2")));
        assert_eq!(sale.net_cash, Some(d("268")));
        assert_eq!(sale.asset_category.as_deref(), Some("STK"));
        assert_eq!(trades[1].trade_id, "4");
        assert!(trades[1].is_buy);
    }

    #[test]
    fn reads_the_cash_of_the_base_currency_summary() {
        let xml = r#"<FlexQueryResponse><FlexStatements count="2">
            <FlexStatement accountId="U1"><CashReport>
              <CashReportCurrency accountId="U1" currency="BASE_SUMMARY" endingCash="1234.56"/>
              <CashReportCurrency accountId="U1" currency="EUR" endingCash="1000"/>
              <CashReportCurrency accountId="U1" currency="USD" endingCash="255"/>
            </CashReport><OpenPositions/></FlexStatement>
            <FlexStatement accountId="U2"><OpenPositions/></FlexStatement>
            </FlexStatements></FlexQueryResponse>"#;
        let accounts = parse_open_positions(xml).expect("parsed");
        assert_eq!(accounts[0].cash, Some(d("1234.56")));
        assert_eq!(accounts[1].cash, None, "no Cash Report section");
    }

    #[test]
    fn a_cash_report_broken_out_by_day_gives_the_latest_days_cash() {
        let xml = r#"<FlexQueryResponse><FlexStatements count="1">
            <FlexStatement accountId="U1"><CashReport>
              <CashReportCurrency accountId="U1" currency="BASE_SUMMARY" fromDate="20261201" toDate="20261201" endingCash="100"/>
              <CashReportCurrency accountId="U1" currency="BASE_SUMMARY" fromDate="20261202" toDate="20261202" endingCash="250"/>
            </CashReport><OpenPositions/></FlexStatement>
            </FlexStatements></FlexQueryResponse>"#;
        let accounts = parse_open_positions(xml).expect("parsed");
        assert_eq!(accounts[0].cash, Some(d("250")));
    }

    #[test]
    fn a_dated_statement_gives_the_cash_of_each_day_broken_out() {
        let xml = r#"<FlexQueryResponse><FlexStatements count="2">
            <FlexStatement accountId="U1" fromDate="20261126" toDate="20261202"><CashReport>
              <CashReportCurrency currency="BASE_SUMMARY" fromDate="20261201" toDate="20261201" endingCash="100"/>
              <CashReportCurrency currency="EUR" fromDate="20261201" toDate="20261201" endingCash="60"/>
              <CashReportCurrency accountId="U1" currency="BASE_SUMMARY" fromDate="20261202" toDate="20261202" endingCash="250"/>
            </CashReport><Trades/></FlexStatement>
            <FlexStatement accountId="U2" fromDate="20260101" toDate="20261202"><CashReport>
              <CashReportCurrency accountId="U2" currency="BASE_SUMMARY" fromDate="20260101" toDate="20261202" endingCash="900"/>
            </CashReport><Trades/></FlexStatement>
            </FlexStatements></FlexQueryResponse>"#;
        let parsed = parse_trades(xml).expect("parsed");
        let day = |id: &str, date: &str, cash: &str| IbkrCashDay {
            account_id: id.to_owned(),
            date: NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap(),
            cash: d(cash),
        };
        // The row without accountId belongs to its statement; the per-currency row and U2's
        // single figure for the whole range (no "Breakout by Day") are left out.
        assert_eq!(
            parsed.cash_days,
            vec![
                day("U1", "2026-12-01", "100"),
                day("U1", "2026-12-02", "250")
            ]
        );
    }

    #[test]
    fn a_position_without_account_id_belongs_to_its_statement() {
        let xml = r#"<FlexQueryResponse><FlexStatements count="2">
            <FlexStatement accountId="U1"><OpenPositions>
              <OpenPosition symbol="AAPL" position="10" levelOfDetail="SUMMARY"/>
              <OpenPosition accountId="U1" symbol="IWDA" position="5" levelOfDetail="SUMMARY"/>
            </OpenPositions></FlexStatement>
            <FlexStatement accountId="U2"><OpenPositions>
              <OpenPosition accountId=" " symbol="MSFT" position="3" levelOfDetail="SUMMARY"/>
            </OpenPositions></FlexStatement>
            </FlexStatements></FlexQueryResponse>"#;
        let accounts = parse_open_positions(xml).expect("parsed");
        let ids: Vec<&str> = accounts.iter().map(|a| a.account_id.as_str()).collect();
        assert_eq!(ids, ["U1", "U2"], "no account with an empty id");
        assert_eq!(accounts[0].positions.len(), 2);
        assert_eq!(accounts[0].positions[0].account_id.as_deref(), Some("U1"));
        assert_eq!(accounts[1].positions.len(), 1);
        assert_eq!(accounts[1].positions[0].symbol.as_deref(), Some("MSFT"));
    }
}
