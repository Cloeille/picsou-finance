//! Provider names the valuation depends on, hoisted from the sync services that own them, and
//! the account classifications built on them.

use super::model::{Account, AccountType};

pub const BOURSE_DIRECT: &str = "Bourse Direct";
pub const AMUNDI: &str = "Amundi Épargne Salariale";
pub const CMES: &str = "Crédit Mutuel Épargne Salariale";
pub const GROUPAMA_ES: &str = "Groupama Épargne Salariale";
pub const GROUPAMA_ES_ID_PREFIX: &str = "groupama_es_";

/// Groupama originally keyed plans only by label. The empty owner represents those
/// accounts and cannot match a new login. A portal plan id must not supply its own owner.
pub(crate) fn groupama_login(external: &str) -> Option<&str> {
    let tail = external.strip_prefix(GROUPAMA_ES_ID_PREFIX)?;
    let (owner, plan) = match tail.split_once('_') {
        Some((owner, plan))
            if owner.len() == 32 && owner.bytes().all(|c| c.is_ascii_hexdigit()) =>
        {
            (owner, plan)
        }
        Some(_) => return None,
        None => ("", tail),
    };
    (!plan.is_empty() && plan.len() <= 54 && plan.bytes().all(|c| c.is_ascii_alphanumeric()))
        .then_some(owner)
}

pub const NATIXIS: &str = "Natixis Interépargne";
pub const LINXEA: &str = "Linxea";
pub const BOURSO: &str = "BoursoBank";
pub const FORTUNEO: &str = "Fortuneo";
pub const BNP: &str = "BNP Paribas";
pub const BRICKS: &str = "Bricks";
pub const HELLO_BANK: &str = "Hello bank!";
pub const CIC: &str = "CIC";
/// Crédit Mutuel accounts the CIC connector imports; Enable Banking names its own the same.
pub const CREDIT_MUTUEL: &str = "Crédit Mutuel";
pub const SOCIETE_GENERALE: &str = "Société Générale";
pub const CAISSE_EPARGNE: &str = "Caisse d'Epargne";
/// The externalAccountId prefix of Caisse d'Epargne accounts.
pub const CAISSE_EPARGNE_ID_PREFIX: &str = "ce_";
pub const BANQUE_POPULAIRE: &str = "Banque Populaire";
/// The externalAccountId prefix of Banque Populaire accounts.
pub const BANQUE_POPULAIRE_ID_PREFIX: &str = "bp_";
pub const PREMIERE_BRIQUE: &str = "La Première Brique";

/// The affirmative allow-list of sidecar banks that get a per-job history sweep, as
/// `external_account_id` prefixes. Source identity is the prefix (or the requisition id for
/// Enable Banking), never the display `provider` label: `bnp_` covers both BNP Paribas and
/// Hello bank! (one platform, two labels), and a label can be user-edited. Only feeds
/// proven complete over their window (a feed that silently drops rows would offset every earlier
/// day, and `ON CONFLICT DO NOTHING` would keep the wrong days). Each entry names the doc line
/// that proves it. Trade Republic (`tr_`) is deliberately absent: trade-republic.md:159 calls
/// its ledger "deliberately partial (TRANSFER_IN/OUT excluded)".
pub const COMPLETE_LEDGER_PREFIXES: &[&str] = &[
    // bourso-bank.md:34,59-60 — 90 days per account from its own /mouvements page; aggregated third-party accounts are excluded entirely
    "bourso_",
];

/// The `external_account_id` prefix of Revolut accounts. Source identity is the prefix, never
/// the display `provider` label, which is user-editable; rows synced before the prefix existed
/// still carry the raw Revolut id, so lookups match both forms.
pub const REVOLUT_ID_PREFIX: &str = "revolut_";

/// The affirmative allow-list of non-sidecar sources covered by the member-wide sweep, as
/// `external_account_id` prefixes (Enable Banking accounts are covered by their requisition id
/// instead). Only feeds proven complete over their window: revolut-sidecar.md:96 — the bounded
/// 90-day window is fetched for every real pocket, and non-EUR pockets import no transactions at
/// all, so their ledger is empty and nothing is drawn for them. The match is on the stored id
/// prefix, never on the editable `provider` label (#1447).
pub const COMPLETE_LEDGER_ID_PREFIXES: &[&str] = &[REVOLUT_ID_PREFIX];

/// Whether a stored `external_account_id` carries one of the allow-listed prefixes.
pub fn has_complete_ledger_id(external_account_id: Option<&str>) -> bool {
    external_account_id.is_some_and(|id| {
        COMPLETE_LEDGER_ID_PREFIXES
            .iter()
            .any(|prefix| id.starts_with(prefix))
    })
}

/// Providers that report an authoritative EUR valuation of every holding: a partial market total
/// would understate them, so their own total wins when a line cannot be priced, moved by the
/// quotes of the lines they valued (`value_holdings`).
pub const PROVIDER_VALUED: &[&str] = &[
    BOURSE_DIRECT,
    AMUNDI,
    CMES,
    NATIXIS,
    BOURSO,
    FORTUNEO,
    BNP,
    HELLO_BANK,
];

/// Accounts never priced from market quotes: Natixis, CMES and Groupama employer funds
/// are quoted nowhere, so a quote found for one of their tickers belongs to another instrument,
/// and asking for their internal fund codes only gets 404s. La Première Brique's
/// lines are loans, each carrying its own value (the capital still owed). Linxea and
/// Groupama are recognized by their imported account ids so manual portfolios keep live prices.
pub const NEVER_MARKET_PRICED: &[&str] = &[NATIXIS, CMES, PREMIERE_BRIQUE];

/// The fund codes these syncs store as tickers (their `fund_code_prefix`).
pub const NATIXIS_FUND_CODE_PREFIX: &str = "NATIXIS-";
pub const CMES_FUND_CODE_PREFIX: &str = "CMES-";
pub const GROUPAMA_ES_FUND_CODE_PREFIX: &str = "GES-";
/// The ticker of a Linxea support without an ISIN (the euro fund).
pub const LINXEA_FUND_CODE_PREFIX: &str = "LINXEA-";
/// The prefix of La Première Brique's loan and subscription lines.
pub const PREMIERE_BRIQUE_LINE_PREFIX: &str = "LPB-";

/// The prefix of a line no market quotes, whatever its source: a position reported with neither
/// an ISIN nor a ticker is stored under it (the snapshot contract of #1264).
pub const UNLISTED_LINE_PREFIX: &str = "UNLISTED-";

/// The service hashes the support id or label to 24 hex digits. A public symbol can
/// start with GES- too. Only this precise format is private.
pub(crate) fn is_groupama_fund_code(upper: &str) -> bool {
    upper
        .strip_prefix(GROUPAMA_ES_FUND_CODE_PREFIX)
        .is_some_and(|code| code.len() == 24 && code.bytes().all(|c| c.is_ascii_hexdigit()))
}

pub(crate) fn is_groupama_plan(account: &Account) -> bool {
    account
        .external_account_id
        .as_deref()
        .and_then(groupama_login)
        .is_some()
}

pub(crate) fn is_synced_groupama(account: &Account) -> bool {
    !account.is_manual && is_groupama_plan(account)
}

/// No market quotes an employee savings or Linxea fund code, a La Première Brique loan
/// or an unlisted line. Skip price, history and dividend queries for these keys.
pub fn is_fund_code(ticker: &str) -> bool {
    let upper = ticker.trim().to_uppercase();
    [
        NATIXIS_FUND_CODE_PREFIX,
        CMES_FUND_CODE_PREFIX,
        LINXEA_FUND_CODE_PREFIX,
        PREMIERE_BRIQUE_LINE_PREFIX,
        UNLISTED_LINE_PREFIX,
    ]
    .iter()
    .any(|prefix| upper.starts_with(prefix))
        || is_groupama_fund_code(&upper)
}

/// Whether a provider can be asked for a line's security profile (sector, country, composition).
/// Keep private Groupama codes and La Première Brique loans out of the weekly sweep.
/// Unlisted lines already get their profile from their source (`connectors::snapshot::classification`).
/// A ticker never fetched goes first, so querying those lines would crowd out public instruments.
pub fn has_security_profile(ticker: &str) -> bool {
    let upper = ticker.trim().to_uppercase();
    ![PREMIERE_BRIQUE_LINE_PREFIX, UNLISTED_LINE_PREFIX]
        .iter()
        .any(|prefix| upper.starts_with(prefix))
        && !is_groupama_fund_code(&upper)
}

/// The names built-in code knows accounts by: what the connectors write as `account.provider`,
/// and the older labels some of them still match (BoursoBank's and Hello bank!'s families,
/// PayPal). Syncs and the valuation still find accounts by that label (the lists above, the
/// Trade Republic import), so an account written for another source must never carry one. The
/// regional Banque Populaire names are covered by their family name in [`is_built_in_name`].
const BUILT_IN_NAMES: &[&str] = &[
    BOURSE_DIRECT,
    AMUNDI,
    "Amundi",
    CMES,
    GROUPAMA_ES,
    NATIXIS,
    BOURSO,
    FORTUNEO,
    BNP,
    BRICKS,
    HELLO_BANK,
    CIC,
    CREDIT_MUTUEL,
    CAISSE_EPARGNE,
    BANQUE_POPULAIRE,
    PREMIERE_BRIQUE,
    SOCIETE_GENERALE,
    "American Express",
    "Amex",
    "Binance",
    "Boursorama",
    "Boursorama Banque",
    "CORUM",
    "DEGIRO",
    "Finary",
    "Hello bank",
    "Interactive Brokers",
    "Kraken",
    "La Banque Postale",
    "Linxea",
    "Louve",
    "Louve Invest",
    "Meria",
    "OKX",
    "PayPal",
    "Revolut",
    "SimpleFIN",
    "Sofidy",
    "Trade Republic",
    "Wise Jars",
    "Yomoni",
];

/// Whether `name` is a built-in connector's, whatever its case and outer spaces. A name holding
/// "Banque Populaire" is one: each regional bank stamps its own ("BRED Banque Populaire").
pub fn is_built_in_name(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    name.contains(&BANQUE_POPULAIRE.to_lowercase())
        || BUILT_IN_NAMES.iter().any(|n| n.to_lowercase() == name)
}

/// AccountService.isProviderValued: a synced CORUM Life, Yomoni or Linxea contract, or a
/// provider-valued provider.
pub fn is_provider_valued(account: &Account) -> bool {
    is_synced_groupama(account)
        || account.is_synced_corum_life()
        || account.is_synced_yomoni_life()
        || account.is_synced_linxea()
        || account
            .provider
            .as_deref()
            .is_some_and(|p| PROVIDER_VALUED.contains(&p))
}

/// What the stored key of every account written for a source outside Picsou starts with (#1264).
pub const PUSHED_ACCOUNT_PREFIX: &str = "ext_";

/// Whether a source outside Picsou writes this account: its figures and its past are what the
/// source states, never what Picsou works out from its lines or its operations.
pub fn is_pushed(account: &Account) -> bool {
    account
        .external_account_id
        .as_deref()
        .is_some_and(|key| key.starts_with(PUSHED_ACCOUNT_PREFIX))
}

pub fn is_never_market_priced(account: &Account) -> bool {
    is_synced_groupama(account)
        || account.is_synced_linxea()
        || account
            .provider
            .as_deref()
            .is_some_and(|p| NEVER_MARKET_PRICED.contains(&p))
}

/// CaisseEpargneSyncService.isInsurerContract: a synced PER or assurance vie of Caisse d'Epargne
/// or Banque Populaire, valued from the insurer's own unit prices.
///
/// Sync provenance (`ce_` / `bp_` external id prefix) is authoritative whenever an external id is
/// present, so renaming the user-editable `provider` label never drops classification between
/// syncs and accounts synced from other providers cannot be misclassified. When `external_account_id`
/// is absent (legacy rows without a stored external id), falls back to the provider name for
/// backwards compatibility.
pub fn is_insurer_contract(account: &Account) -> bool {
    if !matches!(
        account.account_type,
        AccountType::Per | AccountType::AssuranceVie
    ) || account.is_manual
    {
        return false;
    }
    match account
        .external_account_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())
    {
        Some(id) => {
            id.starts_with(CAISSE_EPARGNE_ID_PREFIX) || id.starts_with(BANQUE_POPULAIRE_ID_PREFIX)
        }
        None => {
            let provider = account.provider.as_deref();
            provider == Some(CAISSE_EPARGNE)
                || provider.is_some_and(|p| p.starts_with(BANQUE_POPULAIRE))
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use rust_decimal::Decimal;

    use super::*;

    fn account(
        account_type: AccountType,
        is_manual: bool,
        external_id: Option<&str>,
        provider: Option<&str>,
    ) -> Account {
        let now = DateTime::from_timestamp(1_768_474_800, 0).expect("fixed timestamp");
        Account {
            id: 1,
            member_id: 1,
            name: "Contract".to_owned(),
            account_type,
            provider: provider.map(str::to_owned),
            currency: "EUR".to_owned(),
            current_balance: Decimal::ZERO,
            cash_balance: None,
            last_synced_at: None,
            payment_due_amount: None,
            payment_due_date: None,
            card_nature: None,
            reward_points: None,
            external_account_id: external_id.map(str::to_owned),
            is_manual,
            color: "#8b5cf6".to_owned(),
            iban: None,
            ticker: None,
            logo_url: None,
            logo_key: None,
            institution_name: None,
            institution_domain: None,
            requisition_id: None,
            opened_at: None,
            provider_invested_eur: None,
            provider_paid_in_eur: None,
            scheduled_payment_eur: None,
            scheduled_payment_cadence: None,
            deleted_at: None,
            parent_account_id: None,
            hidden: false,
            tracked_isin: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn la_premiere_brique_lines_are_never_market_priced() {
        assert!(is_fund_code("LPB-0A1B2C"));
        assert!(is_fund_code("lpb-sub-0a1b2c"));
        assert!(!is_fund_code("LPBX"));
        let lpb = account(
            AccountType::Crowdfunding,
            false,
            Some("premiere_brique_loans"),
            Some(PREMIERE_BRIQUE),
        );
        assert!(is_never_market_priced(&lpb));
        assert!(!has_security_profile("lpb-operation-0A1B2C"));
        assert!(has_security_profile("NATIXIS-123"));
        assert!(has_security_profile("CW8"));
    }

    #[test]
    fn complete_ledger_id_prefixes_match_ids_never_labels() {
        assert!(has_complete_ledger_id(Some("revolut_8f2c")));
        assert!(!has_complete_ledger_id(Some("8f2c-revolut")));
        assert!(!has_complete_ledger_id(Some("bourso_chk-1")));
        assert!(!has_complete_ledger_id(Some("ce_1")));
        assert!(!has_complete_ledger_id(None));
        assert!(!has_complete_ledger_id(Some("")));
        // The user-editable provider label is not an id: "Revolut" alone matches nothing.
        assert!(!has_complete_ledger_id(Some("Revolut")));
    }

    #[test]
    fn an_unlisted_line_is_never_quoted_and_the_fund_codes_keep_their_rules() {
        assert!(is_fund_code("UNLISTED-0A1B2C3D4E5F6071"));
        assert!(is_fund_code("unlisted-0a1b"));
        assert!(!has_security_profile("UNLISTED-0A1B2C3D4E5F6071"));
        assert!(!is_fund_code("UNLISTED"));
        // Natixis and CMES fund codes are still never quoted and still profiled; a La Première
        // Brique line is neither; a market ticker is both.
        for (ticker, fund_code, profiled) in [
            ("NATIXIS-123", true, true),
            ("CMES-456", true, true),
            ("LPB-OPERATION-0A1B2C", true, false),
            ("CW8", false, true),
        ] {
            assert_eq!(is_fund_code(ticker), fund_code, "{ticker}");
            assert_eq!(has_security_profile(ticker), profiled, "{ticker}");
        }
    }

    #[test]
    fn every_sidecar_bank_and_valuation_list_name_is_built_in() {
        for bank in crate::ledger::sidecar::SidecarBank::ALL {
            assert!(is_built_in_name(bank.label()), "{}", bank.label());
        }
        for name in PROVIDER_VALUED.iter().chain(NEVER_MARKET_PRICED) {
            assert!(is_built_in_name(name), "{name}");
        }
        for exchange in crate::sync::exchanges::model::ExchangeType::ALL {
            assert!(is_built_in_name(exchange.as_str()), "{exchange:?}");
        }
        // The connectors whose constant is public; the others' names are repeated below.
        for name in [
            crate::connectors::corum::life::PROVIDER,
            crate::sync::louve::scpi::PROVIDER,
            crate::sync::louve::scpi::DISPLAY_NAME,
            crate::sync::wise::PROVIDER,
            crate::sync::yomoni::PROVIDER,
        ] {
            assert!(is_built_in_name(name), "{name}");
        }
        // Trade Republic (CSV import, import window, reconnection) and Revolut (its wallets,
        // its status) find their accounts by this name alone; BoursoBank and BNP also match
        // their older labels (their `PROVIDER_FAMILY`), PayPal its own whatever the case, and
        // each regional Banque Populaire stamps its official name.
        for name in [
            "Trade Republic",
            "Revolut",
            "DEGIRO",
            "American Express",
            "Interactive Brokers",
            "La Banque Postale",
            "SimpleFIN",
            "Boursorama",
            "Boursorama Banque",
            "Hello bank",
            "Hello Bank",
            "paypal",
            "Banque Populaire Val de France",
            "BRED Banque Populaire",
        ] {
            assert!(is_built_in_name(name), "{name}");
        }
        assert!(is_built_in_name("  fortuneo "));
        assert!(!is_built_in_name("My Club"));
    }

    #[test]
    fn insurer_contract_uses_bpce_provenance_with_legacy_fallback() {
        let cases = [
            // Synced ce_ / bp_ PER and assurance vie stay classified even after provider rename/clear.
            (
                AccountType::Per,
                false,
                Some("ce_1"),
                Some(CAISSE_EPARGNE),
                true,
            ),
            (AccountType::Per, false, Some("ce_1"), Some("Custom"), true),
            (AccountType::Per, false, Some("ce_1"), None, true),
            (
                AccountType::AssuranceVie,
                false,
                Some("ce_2"),
                Some("Custom"),
                true,
            ),
            (
                AccountType::Per,
                false,
                Some("bp_1"),
                Some("BRED Banque Populaire"),
                true,
            ),
            (
                AccountType::AssuranceVie,
                false,
                Some("bp_2"),
                Some("Custom"),
                true,
            ),
            // Manual accounts never qualify.
            (
                AccountType::Per,
                true,
                Some("ce_1"),
                Some(CAISSE_EPARGNE),
                false,
            ),
            (
                AccountType::AssuranceVie,
                true,
                None,
                Some(CAISSE_EPARGNE),
                false,
            ),
            // Account-type guard stays enforced.
            (
                AccountType::Checking,
                false,
                Some("ce_3"),
                Some(CAISSE_EPARGNE),
                false,
            ),
            (
                AccountType::Pea,
                false,
                Some("ce_4"),
                Some(CAISSE_EPARGNE),
                false,
            ),
            // Foreign synced provenance is not misclassified if provider is renamed.
            (
                AccountType::AssuranceVie,
                false,
                Some("corum_life_1"),
                Some(CAISSE_EPARGNE),
                false,
            ),
            (
                AccountType::Per,
                false,
                Some("bourso_1"),
                Some("Banque Populaire Rives de Paris"),
                false,
            ),
            // Legacy non-manual rows without external_account_id fall back to provider name.
            (AccountType::Per, false, None, Some(CAISSE_EPARGNE), true),
            (
                AccountType::AssuranceVie,
                false,
                None,
                Some("Banque Populaire Val de France"),
                true,
            ),
            (AccountType::AssuranceVie, false, None, Some("CORUM"), false),
        ];
        for (kind, is_manual, ext_id, provider, expected) in cases {
            assert_eq!(
                is_insurer_contract(&account(kind, is_manual, ext_id, provider)),
                expected,
                "case=({kind:?}, manual={is_manual}, ext={ext_id:?}, provider={provider:?})"
            );
        }
    }

    #[test]
    fn manual_linxea_accounts_keep_market_pricing_while_synced_contracts_follow_external_id() {
        for kind in [AccountType::AssuranceVie, AccountType::Per] {
            let manual = account(kind, true, None, Some(LINXEA));
            assert!(!is_provider_valued(&manual));
            assert!(!is_never_market_priced(&manual));
            assert!(!manual.is_synced_insurer_contract_with_cost_basis());

            let synced = account(kind, false, Some("linxea_1"), Some(LINXEA));
            assert!(is_provider_valued(&synced));
            assert!(is_never_market_priced(&synced));
            assert!(synced.is_synced_insurer_contract_with_cost_basis());

            // Editing the provider label on a synced Linxea contract preserves its classification.
            let renamed = account(kind, false, Some("linxea_1"), Some("My insurer"));
            assert!(is_provider_valued(&renamed));
            assert!(is_never_market_priced(&renamed));
            assert!(renamed.is_synced_insurer_contract_with_cost_basis());
        }
    }

    #[test]
    fn manual_life_insurer_providers_never_alter_valuation_mode() {
        let insurers = [
            "CNP Assurances",
            "Suravenir",
            "Groupama",
            "Abeille Assurances",
            "Generali",
            "Spirica",
            "AXA",
            "Allianz",
            "Predica (Crédit Agricole Assurances)",
            "Cardif (BNP Paribas)",
            "Sogecap (Société Générale)",
            "MACIF",
            "MAIF",
            "Apicil",
            "SwissLife",
            "AG2R La Mondiale",
        ];
        for kind in [AccountType::AssuranceVie, AccountType::Per] {
            for insurer in insurers {
                let manual = account(kind, true, None, Some(insurer));
                assert!(
                    !is_provider_valued(&manual),
                    "{insurer} ({kind:?}) must not be provider-valued"
                );
                assert!(
                    !is_never_market_priced(&manual),
                    "{insurer} ({kind:?}) must not disable market pricing"
                );
                assert!(
                    !is_insurer_contract(&manual),
                    "{insurer} ({kind:?}) must not be treated as a synced BPCE insurer contract"
                );
            }
        }
    }
}
