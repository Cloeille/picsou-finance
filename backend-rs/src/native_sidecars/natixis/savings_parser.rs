//! Maps Natixis Interépargne `savings` and `products` responses to Picsou plans.
//!
//! Faithful port of `services/natixis-auth/savings_parser.py`.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde_json::{Map, Value};

use super::contract::{PlanPayload, PositionPayload};

pub const FORMAT_CHANGED: &str = "UPSTREAM_FORMAT_CHANGED";
pub const PORTFOLIO_INCOMPLETE: &str = "PORTFOLIO_INCOMPLETE";

const FUND: &str = "FUND";
const DIRECTED_SCHEME: &str = "DIRECTED_SCHEME";

// Same tolerance as the backend's SyncValues.moneyClose.
const MONEY_ABSOLUTE_TOLERANCE: Decimal = Decimal::from_parts(5, 0, 0, false, 2); // 0.05
const MONEY_RELATIVE_TOLERANCE: Decimal = Decimal::from_parts(1, 0, 0, false, 3); // 0.001

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavingsFormatError {
    pub code: &'static str,
    pub message: String,
}

impl SavingsFormatError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for SavingsFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SavingsFormatError {}

pub fn money_close(actual: Decimal, expected: Decimal) -> bool {
    let Some(diff) = actual.checked_sub(expected).map(|d| d.abs()) else {
        return false;
    };
    let Some(rel_tol) = expected.abs().checked_mul(MONEY_RELATIVE_TOLERANCE) else {
        return false;
    };
    let tolerance = MONEY_ABSOLUTE_TOLERANCE.max(rel_tol);
    diff <= tolerance
}

fn parse_decimal_str(raw: &str, what: &str) -> Result<Decimal, SavingsFormatError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SavingsFormatError::new(
            FORMAT_CHANGED,
            format!("{what} is not a number"),
        ));
    }
    Decimal::from_str(trimmed)
        .or_else(|_| Decimal::from_scientific(trimmed))
        .map_err(|_| SavingsFormatError::new(FORMAT_CHANGED, format!("{what} is not a number")))
}

pub(crate) fn parse_decimal_opt(
    value: Option<&Value>,
    what: &str,
    required: bool,
) -> Result<Option<Decimal>, SavingsFormatError> {
    match value {
        None | Some(Value::Null) => {
            if required {
                Err(SavingsFormatError::new(
                    FORMAT_CHANGED,
                    format!("{what} is not a number"),
                ))
            } else {
                Ok(None)
            }
        }
        Some(Value::Number(n)) => parse_decimal_str(&n.to_string(), what).map(Some),
        Some(Value::String(s)) => parse_decimal_str(s, what).map(Some),
        Some(_) => Err(SavingsFormatError::new(
            FORMAT_CHANGED,
            format!("{what} is not a number"),
        )),
    }
}

pub(crate) fn parse_decimal(
    value: Option<&Value>,
    what: &str,
) -> Result<Decimal, SavingsFormatError> {
    parse_decimal_opt(value, what, true)?
        .ok_or_else(|| SavingsFormatError::new(FORMAT_CHANGED, format!("{what} is not a number")))
}

pub(crate) fn parse_amount_opt(
    holder: &Map<String, Value>,
    key: &str,
    what: &str,
    required: bool,
) -> Result<Option<Decimal>, SavingsFormatError> {
    let Some(node) = holder.get(key) else {
        if required {
            return Err(SavingsFormatError::new(
                FORMAT_CHANGED,
                format!("{what} is missing"),
            ));
        }
        return Ok(None);
    };
    if node.is_null() {
        if required {
            return Err(SavingsFormatError::new(
                FORMAT_CHANGED,
                format!("{what} is missing"),
            ));
        }
        return Ok(None);
    }
    let Some(obj) = node.as_object() else {
        return Err(SavingsFormatError::new(
            FORMAT_CHANGED,
            format!("{what} is not an amount"),
        ));
    };
    let value = obj.get("value");
    if matches!(value, None | Some(Value::Null)) && !required {
        return Ok(None);
    }
    // Natixis tags every amount with its currency. The backend books everything
    // in EUR, so any other or a missing code fails closed instead of being
    // stored as euros.
    if obj.get("currencyCode").and_then(Value::as_str) != Some("EUR") {
        return Err(SavingsFormatError::new(
            FORMAT_CHANGED,
            format!("{what} is not in EUR"),
        ));
    }
    parse_decimal_opt(value, what, required)
}

pub(crate) fn parse_amount(
    holder: &Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Decimal, SavingsFormatError> {
    parse_amount_opt(holder, key, what, true)?
        .ok_or_else(|| SavingsFormatError::new(FORMAT_CHANGED, format!("{what} is missing")))
}

pub(crate) fn parse_text_opt(
    value: Option<&Value>,
    what: &str,
    required: bool,
) -> Result<Option<String>, SavingsFormatError> {
    if let Some(Value::String(s)) = value {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Ok(Some(trimmed.to_owned()));
        }
    }
    if required {
        Err(SavingsFormatError::new(
            FORMAT_CHANGED,
            format!("{what} is missing"),
        ))
    } else {
        Ok(None)
    }
}

pub(crate) fn parse_text(value: Option<&Value>, what: &str) -> Result<String, SavingsFormatError> {
    parse_text_opt(value, what, true)?
        .ok_or_else(|| SavingsFormatError::new(FORMAT_CHANGED, format!("{what} is missing")))
}

fn items<'a>(payload: &'a Value, what: &str) -> Result<&'a Vec<Value>, SavingsFormatError> {
    payload
        .as_object()
        .and_then(|obj| obj.get("items"))
        .and_then(Value::as_array)
        .ok_or_else(|| SavingsFormatError::new(FORMAT_CHANGED, format!("{what} has no item list")))
}

fn collect_compartments<'a>(
    holder: &'a Map<String, Value>,
    depth: usize,
    out: &mut Vec<&'a Map<String, Value>>,
) -> Result<(), SavingsFormatError> {
    if depth > 5 {
        return Err(SavingsFormatError::new(
            FORMAT_CHANGED,
            "Compartments nest too deep",
        ));
    }
    let key = if depth == 0 {
        "compartments"
    } else {
        "subCompartments"
    };
    let Some(node) = holder.get(key) else {
        return Ok(());
    };
    if node.is_null() {
        return Ok(());
    }
    let Some(list) = node.as_array() else {
        return Err(SavingsFormatError::new(
            FORMAT_CHANGED,
            "A compartment is not an object",
        ));
    };
    for item in list {
        let Some(compartment) = item.as_object() else {
            return Err(SavingsFormatError::new(
                FORMAT_CHANGED,
                "A compartment is not an object",
            ));
        };
        out.push(compartment);
        collect_compartments(compartment, depth + 1, out)?;
    }
    Ok(())
}

fn collect_options(
    plan: &Map<String, Value>,
) -> Result<Vec<&Map<String, Value>>, SavingsFormatError> {
    let mut compartments = Vec::new();
    collect_compartments(plan, 0, &mut compartments)?;
    let mut options = Vec::new();
    for compartment in compartments {
        let Some(node) = compartment.get("investmentOptions") else {
            continue;
        };
        if node.is_null() {
            continue;
        }
        let Some(list) = node.as_array() else {
            return Err(SavingsFormatError::new(
                FORMAT_CHANGED,
                "An investment option is not an object",
            ));
        };
        for item in list {
            let Some(option) = item.as_object() else {
                return Err(SavingsFormatError::new(
                    FORMAT_CHANGED,
                    "An investment option is not an object",
                ));
            };
            options.push(option);
        }
    }
    Ok(options)
}

fn is_fund(line: &Map<String, Value>) -> bool {
    match line.get("type") {
        None | Some(Value::Null) => true,
        Some(Value::String(kind)) => kind == FUND,
        Some(_) => false,
    }
}

/// A fund line and Natixis' fund id for it, when it gives one.
type FundLine<'a> = (&'a Map<String, Value>, Option<i64>);

/// A plan's fund lines.
///
/// A managed allocation (`DIRECTED_SCHEME`) is not a fund but a set of them, listed in its
/// `adhesionFundList`: its funds are the lines, and must add up to its amount. They carry
/// their fund id as `id`, in digits, where a plan's own fund line has `fundId`.
fn fund_lines(plan: &Map<String, Value>) -> Result<Vec<FundLine<'_>>, SavingsFormatError> {
    let mut lines = Vec::new();
    for option in collect_options(plan)? {
        if is_fund(option) {
            lines.push((option, option.get("fundId").and_then(Value::as_i64)));
        } else if option.get("type").and_then(Value::as_str) == Some(DIRECTED_SCHEME) {
            let Some(funds) = option.get("adhesionFundList").and_then(Value::as_array) else {
                return Err(SavingsFormatError::new(
                    FORMAT_CHANGED,
                    "A managed allocation lists no funds",
                ));
            };
            let mut held = Decimal::ZERO;
            let mut allocation_lines = Vec::with_capacity(funds.len());
            for fund in funds {
                let Some(fund) = fund.as_object().filter(|fund| is_fund(fund)) else {
                    return Err(SavingsFormatError::new(
                        FORMAT_CHANGED,
                        "A managed allocation holds a line that is not a fund",
                    ));
                };
                held = held
                    .checked_add(parse_amount(fund, "amount", "Fund amount")?)
                    .ok_or_else(|| {
                        SavingsFormatError::new(FORMAT_CHANGED, "Fund amounts out of range")
                    })?;
                allocation_lines.push((fund, allocation_fund_id(fund)));
            }
            let expected = parse_amount(option, "amount", "Managed allocation amount")?;
            if !money_close(held, expected) {
                return Err(SavingsFormatError::new(
                    PORTFOLIO_INCOMPLETE,
                    "Funds do not add up to the managed allocation amount",
                ));
            }
            lines.extend(allocation_lines);
        } else {
            return Err(SavingsFormatError::new(
                FORMAT_CHANGED,
                "An investment option is not a fund",
            ));
        }
    }
    Ok(lines)
}

fn allocation_fund_id(fund: &Map<String, Value>) -> Option<i64> {
    if let Some(fund_id) = fund.get("fundId").and_then(Value::as_i64) {
        return Some(fund_id);
    }
    // Short enough for its `NIE-` code to fit the 20 characters of a fund code.
    let raw = fund.get("id")?.as_str()?;
    if raw.is_empty() || raw.len() > 16 || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

/// Every fund the plans hold, once, in the order they first appear.
pub fn fund_ids(savings: &Value) -> Result<Vec<i64>, SavingsFormatError> {
    let mut seen = HashSet::new();
    let mut ordered = Vec::new();
    for plan_val in items(savings, "savings")? {
        let Some(plan) = plan_val.as_object() else {
            return Err(SavingsFormatError::new(
                FORMAT_CHANGED,
                "A plan is not an object",
            ));
        };
        for (_, fund_id) in fund_lines(plan)? {
            if let Some(fund_id) = fund_id
                && seen.insert(fund_id)
            {
                ordered.push(fund_id);
            }
        }
    }
    Ok(ordered)
}

/// The fund's AMF code (`QS…`) when Natixis lists one; FCPE have no ISIN.
pub fn fund_code(detail: &Value) -> Option<String> {
    let identifiers = detail.as_object()?.get("identifiers")?.as_array()?;
    for identifier in identifiers {
        let Some(obj) = identifier.as_object() else {
            continue;
        };
        if obj.get("type").and_then(Value::as_str) == Some("QS")
            && let Some(value) = obj.get("value").and_then(Value::as_str)
        {
            let len = value.chars().count();
            if len > 0 && len <= 20 {
                return Some(value.to_owned());
            }
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum PositionKey {
    FundId(i64),
    Label(String),
}

fn parse_positions(
    plan: &Map<String, Value>,
    codes: &HashMap<i64, Option<String>>,
) -> Result<Vec<PositionPayload>, SavingsFormatError> {
    let mut index_by_key: HashMap<PositionKey, usize> = HashMap::new();
    let mut merged: Vec<PositionPayload> = Vec::new();

    for (option, fund_id) in fund_lines(plan)? {
        let label = parse_text(option.get("label"), "Fund label")?;
        let key = match fund_id {
            Some(id) => PositionKey::FundId(id),
            None => {
                let k = PositionKey::Label(label.clone());
                if index_by_key.contains_key(&k) {
                    return Err(SavingsFormatError::new(
                        FORMAT_CHANGED,
                        "Two fund lines share a label and have no fund id",
                    ));
                }
                k
            }
        };
        let quantity = parse_decimal(option.get("units"), "Fund units")?;
        let value = parse_amount(option, "amount", "Fund amount")?;
        let pnl = parse_amount_opt(option, "gainsOrLossesAmount", "Fund gains", false)?;
        let unit_value = match option.get("lastValue").and_then(Value::as_object) {
            Some(last_value) => parse_amount_opt(last_value, "amount", "Fund unit value", false)?,
            None => None,
        };

        if let Some(&idx) = index_by_key.get(&key) {
            let line = &mut merged[idx];
            line.quantity = line.quantity.checked_add(quantity).ok_or_else(|| {
                SavingsFormatError::new(FORMAT_CHANGED, "Fund units out of range")
            })?;
            line.value_eur = line.value_eur.checked_add(value).ok_or_else(|| {
                SavingsFormatError::new(FORMAT_CHANGED, "Fund amount out of range")
            })?;
            line.pnl_eur = match (line.pnl_eur, pnl) {
                (Some(existing), Some(added)) => {
                    Some(existing.checked_add(added).ok_or_else(|| {
                        SavingsFormatError::new(FORMAT_CHANGED, "Fund gains out of range")
                    })?)
                }
                _ => None,
            };
        } else {
            let resolved_fund_code = fund_id.map(|id| {
                codes
                    .get(&id)
                    .and_then(|c| c.as_deref())
                    .filter(|c| !c.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("NIE-{id}"))
            });
            let idx = merged.len();
            merged.push(PositionPayload {
                isin: None,
                fund_code: resolved_fund_code,
                label,
                quantity,
                unit_value,
                value_eur: value,
                pnl_eur: pnl,
            });
            index_by_key.insert(key, idx);
        }
    }
    Ok(merged)
}

fn is_truthy_json(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
        Value::Number(n) => n.to_string() != "0",
    }
}

fn is_at_zero(product: &Map<String, Value>) -> Result<bool, SavingsFormatError> {
    let Some(amounts) = product.get("amounts").and_then(Value::as_object) else {
        return Ok(false);
    };
    let total = parse_amount_opt(amounts, "total", "Product total", false)?;
    Ok(total.is_some_and(|t| t.is_zero()))
}

pub fn parse_plans(
    savings: &Value,
    products: &Value,
    employee_id: &str,
    codes: &HashMap<i64, Option<String>>,
) -> Result<Vec<PlanPayload>, SavingsFormatError> {
    let mut plans = Vec::new();
    let mut seen_ids = HashSet::new();

    for plan_val in items(savings, "savings")? {
        let Some(plan) = plan_val.as_object() else {
            return Err(SavingsFormatError::new(
                FORMAT_CHANGED,
                "A plan is not an object",
            ));
        };
        let plan_id = parse_text(plan.get("id"), "Plan id")?;
        let balance = parse_amount(plan, "amount", "Plan amount")?;
        let positions = parse_positions(plan, codes)?;
        let lines_total = positions
            .iter()
            .try_fold(Decimal::ZERO, |acc, p| acc.checked_add(p.value_eur))
            .ok_or_else(|| SavingsFormatError::new(FORMAT_CHANGED, "Fund amounts out of range"))?;
        if !money_close(lines_total, balance) {
            return Err(SavingsFormatError::new(
                PORTFOLIO_INCOMPLETE,
                "Fund lines do not add up to the plan amount",
            ));
        }
        let external_id = format!("natixis_{employee_id}_{plan_id}");
        if external_id.chars().count() > 100 {
            return Err(SavingsFormatError::new(FORMAT_CHANGED, "Plan id too long"));
        }
        if !seen_ids.insert(external_id.clone()) {
            return Err(SavingsFormatError::new(
                FORMAT_CHANGED,
                "Two plans share an id",
            ));
        }
        let name = match parse_text_opt(plan.get("displayableProductLabel"), "Plan label", false)? {
            Some(label) => label,
            None => parse_text(plan.get("family"), "Plan family")?,
        };
        let plan_kind = parse_text_opt(plan.get("family"), "Plan family", false)?;
        let employer = parse_text_opt(plan.get("conventionDenomination"), "Employer", false)?;
        plans.push(PlanPayload {
            external_id,
            name,
            plan_kind,
            employer,
            balance_eur: balance,
            positions,
            snapshot_complete: true,
        });
    }

    // `products` is computed separately: the plans must account for its whole total.
    let Some(info) = products
        .as_object()
        .and_then(|p| p.get("additionalInformation"))
        .and_then(Value::as_object)
    else {
        return Err(SavingsFormatError::new(
            FORMAT_CHANGED,
            "Products carry no totals",
        ));
    };
    // `internalAmounts` covers every plan kept here, the count checked below: Natixis' own
    // (`internalAmountsManagedByNIE`) and a PER an insurer manages, which `savings` lists with
    // the others but Natixis totals apart (`internalAmountsManagedByInsurer`).
    let managed = info
        .get("internalAmounts")
        .filter(|v| is_truthy_json(v))
        .or_else(|| info.get("internalAmountsManagedByNIE"))
        .and_then(Value::as_object);
    let Some(managed) = managed else {
        return Err(SavingsFormatError::new(
            FORMAT_CHANGED,
            "Products carry no Natixis total",
        ));
    };
    let products_total = parse_amount(managed, "total", "Products total")?;

    // Totals alone let a small plan go missing inside the tolerance, and the backend
    // closes a plan it no longer sees: the plan count must match too.
    let natixis_products: Vec<&Map<String, Value>> = items(products, "products")?
        .iter()
        .filter_map(Value::as_object)
        .filter(|o| o.get("internalAccount").and_then(Value::as_bool) == Some(true))
        .collect();
    if natixis_products.len() != plans.len() {
        // `savings` may leave out a plan at 0 that `products` still lists (#1541). Any other gap,
        // a plan at 0 it does list included, is a partial answer.
        let mut products_at_zero = 0;
        for product in &natixis_products {
            products_at_zero += usize::from(is_at_zero(product)?);
        }
        let plans_at_zero = plans.iter().filter(|p| p.balance_eur.is_zero()).count();
        let left_out = products_at_zero.saturating_sub(plans_at_zero);
        let expected = natixis_products.len().saturating_sub(left_out)..natixis_products.len();
        if !expected.contains(&plans.len()) {
            return Err(SavingsFormatError::new(
                PORTFOLIO_INCOMPLETE,
                format!(
                    "Plans and products list a different number of plans ({} and {})",
                    plans.len(),
                    natixis_products.len()
                ),
            ));
        }
    }
    let plans_total = plans
        .iter()
        .try_fold(Decimal::ZERO, |acc, p| acc.checked_add(p.balance_eur))
        .ok_or_else(|| SavingsFormatError::new(FORMAT_CHANGED, "Plan amounts out of range"))?;
    if !money_close(plans_total, products_total) {
        return Err(SavingsFormatError::new(
            PORTFOLIO_INCOMPLETE,
            "Plans do not add up to the products total",
        ));
    }
    Ok(plans)
}
