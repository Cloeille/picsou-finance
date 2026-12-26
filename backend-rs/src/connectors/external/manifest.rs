//! What a connector says of itself at `GET /manifest`: its name, the form its member signs in
//! with, the account types its snapshots may hold. A strict document, like the snapshot: every
//! string is plain text Picsou renders with its own components, bounded here.

use std::sync::LazyLock;

use regex::Regex;

use crate::connectors::snapshot::source::{is_blank, is_printable};
use crate::connectors::snapshot::validate::ACCOUNT_TYPES;
use crate::connectors::snapshot::{CONTRACT_VERSION, ExternalSource, Refusal, logo};
use crate::error::FieldErrors;
use crate::ledger::model::AccountType;

pub const MAX_FIELDS: usize = 6;
pub const MAX_SECOND_FACTORS: usize = 4;
pub const MAX_KEYWORDS: usize = 10;
pub const MAX_OPTIONS: usize = 30;
const NAME_MAX: usize = 40;
const VERSION_MAX: usize = 20;
const DESCRIPTION_MAX: usize = 200;
const NOTICE_MAX: usize = 500;
const LABEL_MAX: usize = 60;
const KEYWORD_MAX: usize = 30;
/// The longest value a field of the form may take.
pub(super) const VALUE_MAX: u32 = 1000;
/// The longest each call may be allowed to last, in seconds.
const INITIATE_CAP: u32 = 180;
/// How long a call lasts when the manifest does not say.
const INITIATE_SECONDS: u32 = 120;
const COMPLETE_SECONDS: u32 = 120;
const COMPLETE_CAP: u32 = 300;
const SYNC_CAP: u32 = 600;
const SYNC_SECONDS: u32 = 300;

static FIELD_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[a-z][a-zA-Z0-9]{0,29}$").expect("regex"));
static FACTOR_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[A-Z][A-Z0-9_]{0,29}$").expect("regex"));
static COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new("^#[0-9a-fA-F]{6}$").expect("regex"));

const CATEGORIES: [&str; 3] = ["banks", "investing", "cryptoAndWealth"];
const FIELD_TYPES: [&str; 6] = ["text", "email", "password", "tel", "numeric", "select"];
const FACTOR_TYPES: [&str; 2] = ["code", "app"];

crate::strict_body! {
    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct Manifest {
        pub contract_version: u32,
        /// Shown in the app and on the accounts (`account.provider`).
        pub name: String,
        /// The connector's own version, shown to the administrator.
        pub version: Option<String>,
        pub description: Option<Localized>,
        pub category: String,
        pub keywords: Option<Vec<String>>,
        /// The colour of a new account, which its member may change.
        pub color: Option<String>,
        /// The connector's mark and the same mark drawn for a dark background: the bytes of a
        /// PNG in base64, never a URL (`snapshot::logo`).
        pub logo: Option<String>,
        pub logo_dark: Option<String>,
        /// The types its snapshots may hold.
        pub account_types: Vec<String>,
        pub login: Login,
        pub capabilities: Option<Capabilities>,
        pub timeouts: Option<Timeouts>,
    }

    /// A text in the member's language, English when theirs is missing.
    #[derive(Debug, Clone)]
    pub struct Localized {
        pub en: String,
        pub fr: Option<String>,
        pub de: Option<String>,
        pub es: Option<String>,
    }

    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct Login {
        /// `form`, the only way to sign in this version drives.
        #[serde(rename = "type")]
        pub login_type: String,
        pub notice: Option<Localized>,
        pub fields: Vec<Field>,
        pub second_factors: Option<Vec<SecondFactor>>,
    }

    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct Field {
        pub id: String,
        #[serde(rename = "type")]
        pub field_type: String,
        pub label: Localized,
        pub hint: Option<Localized>,
        pub required: Option<bool>,
        pub min_length: Option<u32>,
        pub max_length: Option<u32>,
        /// The choices of a `select`.
        pub options: Option<Vec<FieldOption>>,
    }

    #[derive(Debug, Clone)]
    pub struct FieldOption {
        pub value: String,
        pub label: Localized,
    }

    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct SecondFactor {
        /// What `/initiate` answers as `mfaType` when this factor is asked.
        pub id: String,
        #[serde(rename = "type")]
        pub factor_type: String,
        pub label: Localized,
        pub hint: Option<Localized>,
        /// For a code: how many characters, and whether digits only.
        pub length: Option<u32>,
        pub numeric: Option<bool>,
    }

    #[derive(Debug, Clone, Copy, Default)]
    #[serde(rename_all = "camelCase")]
    pub struct Capabilities {
        pub transactions: Option<bool>,
        pub logout: Option<bool>,
        /// Whether a scheduled sync may run with the stored session, nobody present.
        pub unattended_sync: Option<bool>,
    }

    #[derive(Debug, Clone, Copy, Default)]
    #[serde(rename_all = "camelCase")]
    pub struct Timeouts {
        pub initiate_seconds: Option<u32>,
        pub complete_seconds: Option<u32>,
        pub sync_seconds: Option<u32>,
    }
}

impl Manifest {
    /// The account types the connector declared, once [`validate`] accepted them.
    pub fn account_kinds(&self) -> Vec<AccountType> {
        self.account_types
            .iter()
            .filter_map(|name| name.parse().ok())
            .collect()
    }

    pub fn can_logout(&self) -> bool {
        self.capabilities.and_then(|c| c.logout).unwrap_or(false)
    }

    pub fn syncs_unattended(&self) -> bool {
        self.capabilities
            .and_then(|c| c.unattended_sync)
            .unwrap_or(false)
    }

    pub fn brings_transactions(&self) -> bool {
        self.capabilities
            .and_then(|c| c.transactions)
            .unwrap_or(false)
    }

    /// How long `/initiate` may take.
    pub fn initiate_seconds(&self) -> u32 {
        self.timeouts
            .and_then(|t| t.initiate_seconds)
            .unwrap_or(INITIATE_SECONDS)
    }

    /// How long `/complete` may take: a second factor approved in an app stays open that long.
    pub fn complete_seconds(&self) -> u32 {
        self.timeouts
            .and_then(|t| t.complete_seconds)
            .unwrap_or(COMPLETE_SECONDS)
    }

    /// How long `/sync` may take.
    pub fn sync_seconds(&self) -> u32 {
        self.timeouts
            .and_then(|t| t.sync_seconds)
            .unwrap_or(SYNC_SECONDS)
    }

    /// The second factor `/initiate` named, when the manifest declares it.
    pub fn second_factor(&self, id: &str) -> Option<&SecondFactor> {
        let factors = self.login.second_factors.as_deref().unwrap_or_default();
        factors.iter().find(|factor| factor.id == id)
    }
}

/// A connector's logo as Picsou serves it: the PNGs it wrote again, never the bytes it was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo {
    pub light: Vec<u8>,
    pub dark: Option<Vec<u8>>,
}

impl Manifest {
    /// The logo of a manifest that passed [`validate`], None when it sent none.
    pub fn stored_logo(&self) -> Option<Logo> {
        let light = logo::read(self.logo.as_deref()?).ok()?;
        let dark = self
            .logo_dark
            .as_deref()
            .and_then(|dark| logo::read(dark).ok());
        Some(Logo { light, dark })
    }
}

/// The names of the document: what a refusal may say of where it stopped.
const FIELDS: [&str; 38] = [
    "contractVersion",
    "name",
    "version",
    "description",
    "category",
    "keywords",
    "color",
    "logo",
    "logoDark",
    "accountTypes",
    "login",
    "capabilities",
    "timeouts",
    "en",
    "fr",
    "de",
    "es",
    "type",
    "notice",
    "fields",
    "secondFactors",
    "id",
    "label",
    "hint",
    "required",
    "minLength",
    "maxLength",
    "options",
    "value",
    "length",
    "numeric",
    "transactions",
    "logout",
    "unattendedSync",
    "initiateSeconds",
    "completeSeconds",
    "syncSeconds",
    "body",
];

/// The refusal of the strict reader without the connector's own text, which it quotes: the name
/// of a field the contract does not have, a value of the wrong type.
pub(super) fn in_our_words(errors: FieldErrors) -> FieldErrors {
    let ours = |segment: &&str| {
        let (name, index) = segment.split_once('[').unwrap_or((segment, "0]"));
        FIELDS.contains(&name)
            && index
                .strip_suffix(']')
                .is_some_and(|index| index.chars().all(|c| c.is_ascii_digit()))
    };
    let said = |(path, message): (String, String)| {
        let mut known: Vec<&str> = path.split('.').take_while(ours).collect();
        let whole = known.len() == path.split('.').count();
        let unknown = !whole || message.starts_with("unknown field");
        // A name the contract has elsewhere: said of the object that does not take it.
        if whole && unknown {
            known.pop();
        }
        let at = if known.is_empty() {
            "body".to_owned()
        } else {
            known.join(".")
        };
        // Both name a field of the contract.
        let named = ["missing field", "duplicate field"];
        let message = if unknown {
            "has a field the contract does not have there".to_owned()
        } else if named.iter().any(|start| message.starts_with(start)) {
            message
        } else {
            "is not of the expected type".to_owned()
        };
        (at, message)
    };
    errors.into_iter().map(said).collect()
}

#[derive(Default)]
struct Found(FieldErrors);

impl Found {
    fn add(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.0.entry(path.into()).or_insert_with(|| message.into());
    }

    fn text(&mut self, path: &str, value: &str, max: usize) {
        if is_blank(value) || value.chars().count() > max || !value.chars().all(is_printable) {
            self.add(path, format!("must be 1 to {max} printable characters"));
        }
    }

    fn localized(&mut self, path: &str, text: &Localized, max: usize) {
        self.text(&format!("{path}.en"), &text.en, max);
        for (lang, value) in [("fr", &text.fr), ("de", &text.de), ("es", &text.es)] {
            if let Some(value) = value {
                self.text(&format!("{path}.{lang}"), value, max);
            }
        }
    }

    fn one_of(&mut self, path: &str, value: &str, accepted: &[&str]) {
        if !accepted.contains(&value) {
            self.add(path, format!("must be one of {}", accepted.join(", ")));
        }
    }

    fn at_most(&mut self, path: &str, value: Option<u32>, cap: u32) {
        if value.is_some_and(|seconds| seconds == 0 || seconds > cap) {
            self.add(path, format!("must be between 1 and {cap}"));
        }
    }
}

/// Checks a manifest of a version this Picsou speaks, for the connector declared as `id`. Every
/// broken field is reported at once, by its path.
pub fn validate(id: &str, manifest: &Manifest) -> Result<(), FieldErrors> {
    let mut found = Found::default();
    if manifest.contract_version != CONTRACT_VERSION {
        found.add("contractVersion", format!("must be {CONTRACT_VERSION}"));
    }
    found.text("name", &manifest.name, NAME_MAX);
    // The same rule as a pushed snapshot: never the name of a built-in connector.
    if let Err(Refusal::Invalid(errors)) = ExternalSource::new(id, &manifest.name)
        && let Some(message) = errors.get("provider")
    {
        found.add("name", message.clone());
    }
    if let Some(version) = &manifest.version {
        found.text("version", version, VERSION_MAX);
    }
    if let Some(description) = &manifest.description {
        found.localized("description", description, DESCRIPTION_MAX);
    }
    found.one_of("category", &manifest.category, &CATEGORIES);
    let keywords = manifest.keywords.as_deref().unwrap_or_default();
    if keywords.len() > MAX_KEYWORDS {
        found.add(
            "keywords",
            format!("must hold at most {MAX_KEYWORDS} keywords"),
        );
    }
    for (index, keyword) in keywords.iter().take(MAX_KEYWORDS).enumerate() {
        found.text(&format!("keywords[{index}]"), keyword, KEYWORD_MAX);
    }
    if manifest
        .color
        .as_deref()
        .is_some_and(|c| !COLOR.is_match(c))
    {
        found.add("color", "must be a colour such as #0f766e");
    }
    for (field, sent) in [("logo", &manifest.logo), ("logoDark", &manifest.logo_dark)] {
        if let Some(Err(refusal)) = sent.as_deref().map(logo::read) {
            found.add(field, refusal);
        }
    }
    if manifest.logo_dark.is_some() && manifest.logo.is_none() {
        found.add("logoDark", "is only read with logo");
    }
    if manifest.account_types.is_empty() {
        found.add("accountTypes", "must name at least one account type");
    }
    let mut kinds = std::collections::HashSet::new();
    if manifest.account_types.len() > ACCOUNT_TYPES.len()
        || !manifest.account_types.iter().all(|name| kinds.insert(name))
    {
        found.add("accountTypes", "must name each account type once");
    }
    // Past the limit of a list, nothing is checked: a refusal must not outgrow the document.
    let named = manifest.account_types.iter().take(ACCOUNT_TYPES.len());
    for (index, name) in named.enumerate() {
        let known = name
            .parse::<AccountType>()
            .is_ok_and(|kind| ACCOUNT_TYPES.contains(&kind));
        if !known {
            let accepted: Vec<&str> = ACCOUNT_TYPES.iter().map(|t| t.as_str()).collect();
            found.add(
                format!("accountTypes[{index}]"),
                format!("must be one of {}", accepted.join(", ")),
            );
        }
    }
    check_login(&mut found, &manifest.login);
    if let Some(timeouts) = manifest.timeouts {
        found.at_most(
            "timeouts.initiateSeconds",
            timeouts.initiate_seconds,
            INITIATE_CAP,
        );
        found.at_most(
            "timeouts.completeSeconds",
            timeouts.complete_seconds,
            COMPLETE_CAP,
        );
        found.at_most("timeouts.syncSeconds", timeouts.sync_seconds, SYNC_CAP);
    }
    if found.0.is_empty() {
        Ok(())
    } else {
        Err(found.0)
    }
}

fn check_login(found: &mut Found, login: &Login) {
    found.one_of("login.type", &login.login_type, &["form"]);
    if let Some(notice) = &login.notice {
        found.localized("login.notice", notice, NOTICE_MAX);
    }
    if login.fields.is_empty() || login.fields.len() > MAX_FIELDS {
        found.add(
            "login.fields",
            format!("must hold 1 to {MAX_FIELDS} fields"),
        );
    }
    let mut ids = std::collections::HashSet::new();
    for (index, field) in login.fields.iter().take(MAX_FIELDS).enumerate() {
        let path = format!("login.fields[{index}]");
        if !FIELD_ID.is_match(&field.id) {
            found.add(
                format!("{path}.id"),
                "must be 1 to 30 letters or digits, starting with a lowercase letter",
            );
        } else if !ids.insert(field.id.as_str()) {
            found.add(format!("{path}.id"), "must be unique in the form");
        }
        found.one_of(&format!("{path}.type"), &field.field_type, &FIELD_TYPES);
        found.localized(&format!("{path}.label"), &field.label, LABEL_MAX);
        if let Some(hint) = &field.hint {
            found.localized(&format!("{path}.hint"), hint, DESCRIPTION_MAX);
        }
        found.at_most(&format!("{path}.maxLength"), field.max_length, VALUE_MAX);
        if field.min_length.is_some_and(|min| min > VALUE_MAX) {
            found.add(
                format!("{path}.minLength"),
                format!("must be at most {VALUE_MAX}"),
            );
        }
        if let (Some(min), Some(max)) = (field.min_length, field.max_length)
            && min > max
        {
            found.add(format!("{path}.minLength"), "must not exceed maxLength");
        }
        let options = field.options.as_deref().unwrap_or_default();
        if (field.field_type == "select") == options.is_empty() || options.len() > MAX_OPTIONS {
            found.add(
                format!("{path}.options"),
                format!("must hold 1 to {MAX_OPTIONS} choices for a select, and none otherwise"),
            );
        }
        let mut values = std::collections::HashSet::new();
        if !options.iter().all(|option| values.insert(&option.value)) {
            found.add(format!("{path}.options"), "must not repeat a value");
        }
        // A choice the form then refuses could never be sent.
        let lengths = field.min_length.unwrap_or(1)..=field.max_length.unwrap_or(VALUE_MAX);
        for (choice, option) in options.iter().take(MAX_OPTIONS).enumerate() {
            let length = u32::try_from(option.value.chars().count()).unwrap_or(u32::MAX);
            if !lengths.contains(&length) {
                found.add(
                    format!("{path}.options[{choice}].value"),
                    "must respect the field's minLength and maxLength",
                );
            }
            found.text(
                &format!("{path}.options[{choice}].value"),
                &option.value,
                LABEL_MAX,
            );
            found.localized(
                &format!("{path}.options[{choice}].label"),
                &option.label,
                LABEL_MAX,
            );
        }
    }
    let factors = login.second_factors.as_deref().unwrap_or_default();
    if factors.len() > MAX_SECOND_FACTORS {
        found.add(
            "login.secondFactors",
            format!("must hold at most {MAX_SECOND_FACTORS} second factors"),
        );
    }
    let mut ids = std::collections::HashSet::new();
    for (index, factor) in factors.iter().take(MAX_SECOND_FACTORS).enumerate() {
        let path = format!("login.secondFactors[{index}]");
        if !FACTOR_ID.is_match(&factor.id) {
            found.add(
                format!("{path}.id"),
                "must be 1 to 30 capital letters, digits or underscores, starting with a letter",
            );
        } else if !ids.insert(factor.id.as_str()) {
            found.add(format!("{path}.id"), "must be unique in the manifest");
        }
        found.one_of(&format!("{path}.type"), &factor.factor_type, &FACTOR_TYPES);
        found.localized(&format!("{path}.label"), &factor.label, LABEL_MAX);
        if let Some(hint) = &factor.hint {
            found.localized(&format!("{path}.hint"), hint, DESCRIPTION_MAX);
        }
        if factor
            .length
            .is_some_and(|length| length == 0 || length > 12)
        {
            found.add(format!("{path}.length"), "must be between 1 and 12");
        }
    }
}
