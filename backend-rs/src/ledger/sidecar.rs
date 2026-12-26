//! The sidecar contract shared by the bank connectors: the error codes their sidecars return,
//! the banks that speak the strict `{"detail": "<CODE>"}` contract, the common transaction shape
//! and the per-source sync outcome.

use std::fmt;
use std::str::FromStr;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::ledger::model::UnknownVariant;

/// Stable failure codes the connector sidecars return in their `detail` field, persisted on each
/// `*_session.last_sync_error` column. Variant names are the persisted and wire values: never
/// rename one. Which codes a given bank may emit is declared by [`SidecarBank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SidecarErrorCode {
    /// The bank refused the login identifier or the password.
    InvalidCredentials,
    /// The one-time code (SMS, e-mail) was wrong; the same attempt can take another try.
    InvalidOtp,
    /// The verification code by e-mail was wrong, expired, or already used. The caller can retry
    /// with a new one: the portal itself offers to re-send.
    MfaInvalid,
    /// The pending login is unknown, used, expired or belongs to someone else.
    AuthAttemptExpired,
    /// The persisted provider session is no longer accepted.
    SessionExpired,
    /// Nobody approved the app push or mobile confirmation in time.
    AppValidationTimeout,
    /// The saver refused the confirmation request in the app.
    AppValidationCancelled,
    CaptchaBlocked,
    /// BoursoBank parked the login on its fraud-education notice
    /// (`/infos-profil/pedagogie-fraude/...`). The credentials were accepted; the holder must tick
    /// the notice on the bank's website, then retry. Never auto-acknowledged: it is a legal notice.
    FraudAckRequired,
    /// The access holds several identities (`/connexion/lister-identites`) and the sidecar could
    /// not single out the personal one, or found only business identities. Business identities are
    /// not synced.
    IdentitySelectionUnsupported,
    /// The bank asked for a second factor this connector does not drive (SMS, e-mail, Digipass,
    /// Safetrans).
    MfaTypeUnsupported,
    /// The site parked the login on a notice only the saver can act on (terms to accept, contact
    /// details to fill in). The credentials were accepted.
    ActionRequired,
    /// Fortuneo requires the user to defer or complete the MiFID investor profile.
    InvestorProfileRequired,
    /// The first visit to the client space is not finished on the portal -- a choice of
    /// communication channels or a signature to place. Only the account holder can do it.
    FirstVisitPending,
    /// No e-mail address is attached to the account, so no code can be sent. Sofidy's own advice is
    /// to contact the Service Associés.
    EmailUnreachable,
    /// The account is dormant and the portal refuses to authenticate it.
    AccountInactive,
    /// Sofidy's brute-force counter is armed. A wrong password is answered with a JSON body saying
    /// so, and this must never read as INVALID_CREDENTIALS: the fix is to wait, not to retype the
    /// password.
    RateLimited,
    /// The account holds more than one real-estate contract, so one is not unambiguously the
    /// account to sync.
    MultipleContracts,
    /// The login keypad is not the one the sidecar knows; nothing was clicked or sent.
    KeypadChanged,
    /// The user took longer than the keypad's lifetime to click the digits. Nothing was clicked.
    KeypadExpired,
    /// The clicked positions are not a valid choice on a ten-key pad (length or range).
    InvalidPositions,
    InvalidSessionState,
    /// A fetched snapshot was partial or failed financial reconciliation.
    PortfolioIncomplete,
    /// The bank changed an expected page or protocol structure.
    UpstreamFormatChanged,
    /// The bank or the isolated sidecar could not be reached.
    UpstreamUnavailable,
    /// Upstream data was present but malformed or internally inconsistent.
    InvalidData,
    /// An unexpected local failure prevented safe completion.
    InternalError,
}

impl SidecarErrorCode {
    /// Every code, in declaration order.
    pub const ALL: &'static [SidecarErrorCode] = &[
        SidecarErrorCode::InvalidCredentials,
        SidecarErrorCode::InvalidOtp,
        SidecarErrorCode::MfaInvalid,
        SidecarErrorCode::AuthAttemptExpired,
        SidecarErrorCode::SessionExpired,
        SidecarErrorCode::AppValidationTimeout,
        SidecarErrorCode::AppValidationCancelled,
        SidecarErrorCode::CaptchaBlocked,
        SidecarErrorCode::FraudAckRequired,
        SidecarErrorCode::IdentitySelectionUnsupported,
        SidecarErrorCode::MfaTypeUnsupported,
        SidecarErrorCode::ActionRequired,
        SidecarErrorCode::InvestorProfileRequired,
        SidecarErrorCode::FirstVisitPending,
        SidecarErrorCode::EmailUnreachable,
        SidecarErrorCode::AccountInactive,
        SidecarErrorCode::RateLimited,
        SidecarErrorCode::MultipleContracts,
        SidecarErrorCode::KeypadChanged,
        SidecarErrorCode::KeypadExpired,
        SidecarErrorCode::InvalidPositions,
        SidecarErrorCode::InvalidSessionState,
        SidecarErrorCode::PortfolioIncomplete,
        SidecarErrorCode::UpstreamFormatChanged,
        SidecarErrorCode::UpstreamUnavailable,
        SidecarErrorCode::InvalidData,
        SidecarErrorCode::InternalError,
    ];

    /// The persisted and wire name (Java's `name()`).
    pub fn as_str(self) -> &'static str {
        match self {
            SidecarErrorCode::InvalidCredentials => "INVALID_CREDENTIALS",
            SidecarErrorCode::InvalidOtp => "INVALID_OTP",
            SidecarErrorCode::MfaInvalid => "MFA_INVALID",
            SidecarErrorCode::AuthAttemptExpired => "AUTH_ATTEMPT_EXPIRED",
            SidecarErrorCode::SessionExpired => "SESSION_EXPIRED",
            SidecarErrorCode::AppValidationTimeout => "APP_VALIDATION_TIMEOUT",
            SidecarErrorCode::AppValidationCancelled => "APP_VALIDATION_CANCELLED",
            SidecarErrorCode::CaptchaBlocked => "CAPTCHA_BLOCKED",
            SidecarErrorCode::FraudAckRequired => "FRAUD_ACK_REQUIRED",
            SidecarErrorCode::IdentitySelectionUnsupported => "IDENTITY_SELECTION_UNSUPPORTED",
            SidecarErrorCode::MfaTypeUnsupported => "MFA_TYPE_UNSUPPORTED",
            SidecarErrorCode::ActionRequired => "ACTION_REQUIRED",
            SidecarErrorCode::InvestorProfileRequired => "INVESTOR_PROFILE_REQUIRED",
            SidecarErrorCode::FirstVisitPending => "FIRST_VISIT_PENDING",
            SidecarErrorCode::EmailUnreachable => "EMAIL_UNREACHABLE",
            SidecarErrorCode::AccountInactive => "ACCOUNT_INACTIVE",
            SidecarErrorCode::RateLimited => "RATE_LIMITED",
            SidecarErrorCode::MultipleContracts => "MULTIPLE_CONTRACTS",
            SidecarErrorCode::KeypadChanged => "KEYPAD_CHANGED",
            SidecarErrorCode::KeypadExpired => "KEYPAD_EXPIRED",
            SidecarErrorCode::InvalidPositions => "INVALID_POSITIONS",
            SidecarErrorCode::InvalidSessionState => "INVALID_SESSION_STATE",
            SidecarErrorCode::PortfolioIncomplete => "PORTFOLIO_INCOMPLETE",
            SidecarErrorCode::UpstreamFormatChanged => "UPSTREAM_FORMAT_CHANGED",
            SidecarErrorCode::UpstreamUnavailable => "UPSTREAM_UNAVAILABLE",
            SidecarErrorCode::InvalidData => "INVALID_DATA",
            SidecarErrorCode::InternalError => "INTERNAL_ERROR",
        }
    }
}

impl fmt::Display for SidecarErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SidecarErrorCode {
    type Err = UnknownVariant;

    fn from_str(value: &str) -> Result<Self, UnknownVariant> {
        SidecarErrorCode::ALL
            .iter()
            .copied()
            .find(|code| code.as_str() == value)
            .ok_or_else(|| UnknownVariant {
                kind: "SidecarErrorCode",
                value: value.to_owned(),
            })
    }
}

/// A code the bank never declared, refused because its session table's CHECK would reject it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{bank} does not declare {code}")]
pub struct UndeclaredCode {
    pub bank: SidecarBank,
    pub code: SidecarErrorCode,
}

/// The connectors whose sidecar speaks the strict `{"detail": "<CODE>"}` contract, with what differs
/// between them: the bank's name, its `app.sidecars.<name>` entry, the error codes it may emit and
/// the user-facing wording of each. DEGIRO and Revolut stay out: their sidecars do not use the
/// `detail`-code contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SidecarBank {
    Amex,
    Amundi,
    /// Same BPCE platform and sidecar contract as `CAISSE_EPARGNE`, so the same codes.
    BanquePopulaire,
    /// BNP Paribas and Hello bank! (same platform, other base URL). The customer number opens an
    /// attempt, the member clicks the six digits on the bank's shuffled keypad, then confirms the
    /// strong authentication (Clé Digitale app or SMS code). No password or code is ever stored.
    Bnp,
    BourseDirect,
    /// There is no `INVALID_OTP`: BoursoBank's only supported second factor is an app push, so no
    /// code is ever submitted.
    Bourso,
    /// Bricks.co always e-mails a code after the password, so no stored password can log in again
    /// unattended: the session (the browser state, about 30 days) waits for the member to reconnect.
    Bricks,
    /// The codes from `INVALID_CREDENTIALS` to `INVALID_POSITIONS`, bar `SESSION_EXPIRED` and
    /// `INVALID_SESSION_STATE`, belong to the browser login (`/initiate`, `/keypad`, `/complete`).
    /// They can never deactivate a stored session: a failed login says nothing about the session
    /// already held.
    CaisseEpargne,
    /// The sign-in is approved in the bank's mobile app: there is no `INVALID_OTP`, because no code
    /// is submitted. Certicode is no longer the flow for a modern account.
    Lbp,
    /// The second factor is a mobile confirmation or an SMS code, depending on how the saver's
    /// access is set up.
    Cic,
    /// The second factor is a mobile confirmation or an SMS code, depending on how the saver's
    /// access is set up.
    Cmes,
    Corum,
    Fortuneo,
    /// Linxea (assurance vie and PER) asks for an e-mail code on a device it does not know; the
    /// session remembers the device for 30 days, so stored credentials can log in again unattended
    /// while it lasts. Served in-process only (no Python sidecar).
    Linxea,
    /// Natixis always asks for a second factor (SMS, voice call or e-mail code), so no stored
    /// password can log in again unattended: an expired session waits for the saver to reconnect.
    Natixis,
    /// La Première Brique: e-mail and password with a reCAPTCHA v3 token, no second factor. The
    /// session is the browser's cookies, rewritten on every read; nothing re-signs in on its own,
    /// so an expired session waits for the member and a refused reCAPTCHA is never retried.
    PremiereBrique,
    /// Société Générale retail. The code is typed once on the bank's keypad and the sign-in is
    /// approved in the SG app; nothing typed is stored.
    SocieteGenerale,
    Sofidy,
    /// The sidecar logs in with the phone number and PIN, then waits for an in-app confirmation (or
    /// a 4-digit code when TR falls back to the v1 login). It stores no password: the session state
    /// holds only the refresh cookie, the device cookie and the subject. `INVALID_SESSION_STATE`
    /// ends the session, as a refresh cookie the sidecar cannot read can never be renewed.
    TradeRepublic,
    /// A connector that lives outside the repository (#1264): one value whatever their number,
    /// the session's `connector_id` saying which. Its codes are the contract's; its login is
    /// never stored, so a session that ended waits for the member. It is no built-in bank, and
    /// so is not in [`SidecarBank::ALL`]: what names a connector (its label, its source, its
    /// account prefix) comes from the declaration, not from here.
    External,
}

impl SidecarBank {
    /// Every built-in bank, in declaration order. [`SidecarBank::External`] is not one.
    pub const ALL: &'static [SidecarBank] = &[
        SidecarBank::Amex,
        SidecarBank::Amundi,
        SidecarBank::BanquePopulaire,
        SidecarBank::Bnp,
        SidecarBank::BourseDirect,
        SidecarBank::Bourso,
        SidecarBank::Bricks,
        SidecarBank::CaisseEpargne,
        SidecarBank::Lbp,
        SidecarBank::Cic,
        SidecarBank::Cmes,
        SidecarBank::Corum,
        SidecarBank::Fortuneo,
        SidecarBank::Linxea,
        SidecarBank::Natixis,
        SidecarBank::PremiereBrique,
        SidecarBank::SocieteGenerale,
        SidecarBank::Sofidy,
        SidecarBank::TradeRepublic,
    ];

    /// Stable source id shared by the scheduler, connector reports and MCP.
    pub const fn source(self) -> &'static str {
        match self {
            Self::Amex => "amex",
            Self::Amundi => "amundi",
            Self::BanquePopulaire => "banque-populaire",
            Self::Bnp => "bnp",
            Self::BourseDirect => "bourse-direct",
            Self::Bourso => "bourso",
            Self::Bricks => "bricks",
            Self::CaisseEpargne => "caisse-epargne",
            Self::Lbp => "lbp",
            Self::Cic => "cic",
            Self::Cmes => "cmes",
            Self::Corum => "corum",
            Self::Fortuneo => "fortuneo",
            Self::Linxea => "linxea",
            Self::Natixis => "natixis",
            Self::PremiereBrique => "premiere-brique",
            Self::SocieteGenerale => "sg",
            Self::Sofidy => "sofidy",
            Self::TradeRepublic => "trade-republic",
            // Each connector has a source of its own; this one names none of them.
            Self::External => "external",
        }
    }

    pub fn from_source(source: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|bank| bank.source() == source)
    }

    /// Whether a failure leaves the session unusable, so only a fresh login can replace it.
    pub fn ends_session(self, error: SidecarErrorCode) -> bool {
        use SidecarErrorCode::{
            ActionRequired, InvalidCredentials, InvalidSessionState, SessionExpired,
        };
        match self {
            SidecarBank::CaisseEpargne
            | SidecarBank::BanquePopulaire
            | SidecarBank::Bnp
            | SidecarBank::Bricks
            | SidecarBank::Lbp
            | SidecarBank::PremiereBrique
            | SidecarBank::SocieteGenerale
            | SidecarBank::TradeRepublic
            | SidecarBank::External => matches!(error, SessionExpired | InvalidSessionState),
            SidecarBank::Natixis | SidecarBank::Corum | SidecarBank::Linxea => {
                matches!(error, SessionExpired | InvalidCredentials)
            }
            // A sync only meets ActionRequired when it logs in again with the stored password.
            // It is also what a refusal in unknown words reads as, a wrong password included:
            // replayed by every scheduled sync, that password would lock the member's access.
            SidecarBank::Cic | SidecarBank::Cmes => {
                matches!(error, SessionExpired | InvalidCredentials | ActionRequired)
            }
            SidecarBank::Amex
            | SidecarBank::Amundi
            | SidecarBank::BourseDirect
            | SidecarBank::Bourso
            | SidecarBank::Fortuneo
            | SidecarBank::Sofidy => error == SessionExpired,
        }
    }

    /// Some login errors require user action without invalidating a previous good session.
    pub fn needs_reauth(self, error: SidecarErrorCode) -> bool {
        self.ends_session(error)
            || (error == SidecarErrorCode::InvalidCredentials
                && matches!(
                    self,
                    Self::Bourso | Self::Lbp | Self::Bnp | Self::Bricks | Self::SocieteGenerale
                ))
    }

    /// The Java constant name.
    pub fn as_str(self) -> &'static str {
        match self {
            SidecarBank::Amex => "AMEX",
            SidecarBank::Amundi => "AMUNDI",
            SidecarBank::BanquePopulaire => "BANQUE_POPULAIRE",
            SidecarBank::Bnp => "BNP",
            SidecarBank::BourseDirect => "BOURSE_DIRECT",
            SidecarBank::Bourso => "BOURSO",
            SidecarBank::Bricks => "BRICKS",
            SidecarBank::CaisseEpargne => "CAISSE_EPARGNE",
            SidecarBank::Lbp => "LBP",
            SidecarBank::Cic => "CIC",
            SidecarBank::Cmes => "CMES",
            SidecarBank::Corum => "CORUM",
            SidecarBank::Fortuneo => "FORTUNEO",
            SidecarBank::Linxea => "LINXEA",
            SidecarBank::Natixis => "NATIXIS",
            SidecarBank::PremiereBrique => "PREMIERE_BRIQUE",
            SidecarBank::SocieteGenerale => "SOCIETE_GENERALE",
            SidecarBank::Sofidy => "SOFIDY",
            SidecarBank::TradeRepublic => "TRADE_REPUBLIC",
            SidecarBank::External => "EXTERNAL",
        }
    }

    /// The `external_account_id` prefix this bank's accounts carry: the stable source identity
    /// used to scope history reconstruction (e.g. `bnp_` covers Hello bank! too, same platform).
    pub fn id_prefix(self) -> &'static str {
        match self {
            SidecarBank::Amex => "amex_",
            SidecarBank::Amundi => "amundi_",
            SidecarBank::BanquePopulaire => "bp_",
            SidecarBank::Bnp => "bnp_",
            SidecarBank::BourseDirect => "bd_",
            SidecarBank::Bricks => "bricks_",
            SidecarBank::Bourso => "bourso_",
            SidecarBank::CaisseEpargne => "ce_",
            SidecarBank::Lbp => "lbp_",
            SidecarBank::Cic => "cic_",
            SidecarBank::Cmes => "cmes_",
            SidecarBank::Corum => "corum",
            SidecarBank::Fortuneo => "ft_",
            SidecarBank::Linxea => "linxea_",
            SidecarBank::Natixis => "natixis_",
            SidecarBank::PremiereBrique => "premiere_brique_",
            SidecarBank::SocieteGenerale => "sg_",
            SidecarBank::Sofidy => "sofidy_",
            SidecarBank::TradeRepublic => "tr_",
            SidecarBank::External => "ext_",
        }
    }

    /// How the bank is named to the user and in logs ("BoursoBank", "Bourse Direct").
    pub fn label(self) -> &'static str {
        match self {
            SidecarBank::Amex => "Amex",
            SidecarBank::Amundi => "Amundi",
            SidecarBank::BanquePopulaire => "Banque Populaire",
            SidecarBank::Bnp => "BNP Paribas",
            SidecarBank::BourseDirect => "Bourse Direct",
            SidecarBank::Bourso => "BoursoBank",
            SidecarBank::Bricks => "Bricks",
            SidecarBank::CaisseEpargne => "Caisse d'Epargne",
            SidecarBank::Lbp => "La Banque Postale",
            SidecarBank::Cic => "CIC",
            SidecarBank::Cmes => "Crédit Mutuel Épargne Salariale",
            SidecarBank::Corum => "CORUM",
            SidecarBank::Fortuneo => "Fortuneo",
            SidecarBank::Linxea => "Linxea",
            SidecarBank::Natixis => "Natixis Interépargne",
            SidecarBank::PremiereBrique => "La Première Brique",
            SidecarBank::SocieteGenerale => "Société Générale",
            SidecarBank::Sofidy => "Sofidy",
            SidecarBank::TradeRepublic => "Trade Republic",
            SidecarBank::External => "External connector",
        }
    }

    /// The `app.sidecars.<name>` key the sidecar's base URL is read from.
    pub fn service_name(self) -> &'static str {
        match self {
            SidecarBank::Amex => "amex-auth",
            SidecarBank::Amundi => "amundi-auth",
            SidecarBank::BanquePopulaire => "banque-populaire-auth",
            SidecarBank::Bnp => "bnp-auth",
            SidecarBank::BourseDirect => "bourse-direct-auth",
            SidecarBank::Bourso => "bourso-auth",
            SidecarBank::Bricks => "bricks-auth",
            SidecarBank::CaisseEpargne => "caisse-epargne-auth",
            SidecarBank::Lbp => "lbp-auth",
            SidecarBank::Cic => "cic-auth",
            SidecarBank::Cmes => "cmes-auth",
            SidecarBank::Corum => "corum-auth",
            SidecarBank::Fortuneo => "fortuneo-auth",
            SidecarBank::Linxea => "linxea-auth",
            SidecarBank::Natixis => "natixis-auth",
            SidecarBank::PremiereBrique => "premiere-brique-auth",
            SidecarBank::SocieteGenerale => "sg-auth",
            SidecarBank::Sofidy => "sofidy-auth",
            SidecarBank::TradeRepublic => "tr-auth",
            // No service of this name is configured: an external connector's URL is declared.
            SidecarBank::External => "external-connector",
        }
    }

    /// Whether this bank's sessions live in `sidecar_session`; La Banque Postale keeps its own
    /// `lbp_session` table.
    pub fn stored_in_sidecar_session(self) -> bool {
        self != SidecarBank::Lbp
    }

    /// The codes this bank's sidecar declares, in `SidecarErrorCode` order (as Java's EnumSet).
    pub fn codes(self) -> Vec<SidecarErrorCode> {
        SidecarErrorCode::ALL
            .iter()
            .copied()
            .filter(|code| self.declares(*code))
            .collect()
    }

    pub fn declares(self, code: SidecarErrorCode) -> bool {
        self.messages()
            .iter()
            .any(|(declared, _)| *declared == code)
    }

    /// Guards a write to this bank's `last_sync_error`, whose CHECK accepts only [`Self::codes`].
    pub fn require_declared(
        self,
        code: SidecarErrorCode,
    ) -> Result<SidecarErrorCode, UndeclaredCode> {
        if self.declares(code) {
            Ok(code)
        } else {
            Err(UndeclaredCode { bank: self, code })
        }
    }

    /// The code named by `detail`, or None when it is unknown or this bank does not declare it.
    pub fn parse(self, detail: Option<&str>) -> Option<SidecarErrorCode> {
        let code = detail?.parse().ok()?;
        self.declares(code).then_some(code)
    }

    /// The user-facing wording for one of this bank's codes.
    pub fn message(self, code: SidecarErrorCode) -> Result<&'static str, UndeclaredCode> {
        self.messages()
            .iter()
            .find(|(declared, _)| *declared == code)
            .map(|(_, message)| *message)
            .ok_or(UndeclaredCode { bank: self, code })
    }

    fn messages(self) -> &'static [(SidecarErrorCode, &'static str)] {
        use SidecarErrorCode::*;
        match self {
            SidecarBank::Amex => &[
                (InvalidCredentials, "Amex rejected the username or password"),
                (InvalidOtp, "Amex rejected the verification code"),
                (
                    AuthAttemptExpired,
                    "The Amex authentication attempt expired",
                ),
                (SessionExpired, "The Amex session expired"),
                (UpstreamFormatChanged, "The Amex website format changed"),
                (InvalidData, "Amex returned invalid account data"),
                (UpstreamUnavailable, "Amex is temporarily unavailable"),
                (InternalError, "Amex is temporarily unavailable"),
            ],
            SidecarBank::Amundi => &[
                (InvalidCredentials, "Amundi rejected the credentials"),
                (
                    CaptchaBlocked,
                    "Amundi asked for a captcha Picsou cannot solve",
                ),
                (InvalidOtp, "Amundi rejected the verification code"),
                (
                    AppValidationTimeout,
                    "The Amundi app validation was not confirmed in time",
                ),
                (
                    AuthAttemptExpired,
                    "The Amundi authentication attempt expired",
                ),
                (SessionExpired, "The Amundi session expired"),
                (
                    PortfolioIncomplete,
                    "Amundi returned incomplete savings plans",
                ),
                (UpstreamFormatChanged, "The Amundi website format changed"),
                (InvalidData, "Amundi returned invalid savings plan data"),
                (UpstreamUnavailable, "Amundi is temporarily unavailable"),
                (InternalError, "Amundi is temporarily unavailable"),
            ],
            SidecarBank::BanquePopulaire => &[
                (SessionExpired, "The Banque Populaire session expired"),
                (
                    InvalidSessionState,
                    "The stored Banque Populaire session is unusable",
                ),
                (
                    InvalidCredentials,
                    "Banque Populaire refused the identifier or password",
                ),
                (
                    KeypadExpired,
                    "The Banque Populaire keypad expired. Start again.",
                ),
                (
                    InvalidPositions,
                    "The keypad choice is not valid. Start again.",
                ),
                (
                    KeypadChanged,
                    "Banque Populaire changed its login page. Nothing was sent.",
                ),
                (
                    AppValidationTimeout,
                    "The sign-in was not approved in Sécur'Pass in time",
                ),
                (
                    AuthAttemptExpired,
                    "This Banque Populaire sign-in attempt expired. Start again.",
                ),
                (
                    UpstreamFormatChanged,
                    "The Banque Populaire data format changed",
                ),
                (
                    UpstreamUnavailable,
                    "Banque Populaire is temporarily unavailable",
                ),
                (InternalError, "Banque Populaire is temporarily unavailable"),
            ],
            SidecarBank::Bnp => &[
                (
                    SessionExpired,
                    "The BNP Paribas session expired, reconnect to resume syncing",
                ),
                (
                    InvalidSessionState,
                    "The stored BNP Paribas session is unusable",
                ),
                (
                    InvalidCredentials,
                    "BNP Paribas refused the customer number or the code",
                ),
                (
                    KeypadExpired,
                    "The BNP Paribas keypad expired. Start again.",
                ),
                (
                    InvalidPositions,
                    "The keypad choice is not valid. Start again.",
                ),
                (
                    KeypadChanged,
                    "BNP Paribas changed its login page. Nothing was sent.",
                ),
                (
                    MfaTypeUnsupported,
                    "BNP Paribas asked for a strong authentication Picsou does not support",
                ),
                (InvalidOtp, "BNP Paribas rejected the verification code"),
                (
                    AppValidationTimeout,
                    "The sign-in was not approved in the Clé Digitale app in time",
                ),
                (
                    AuthAttemptExpired,
                    "This BNP Paribas sign-in attempt expired. Start again.",
                ),
                (
                    RateLimited,
                    "BNP Paribas locked or delayed further attempts, try again later",
                ),
                (
                    ActionRequired,
                    "BNP Paribas asks for an action on its website before Picsou can sign in",
                ),
                (
                    PortfolioIncomplete,
                    "BNP Paribas returned an incomplete portfolio",
                ),
                (UpstreamFormatChanged, "The BNP Paribas data format changed"),
                (InvalidData, "BNP Paribas returned invalid account data"),
                (
                    UpstreamUnavailable,
                    "BNP Paribas is temporarily unavailable",
                ),
                (InternalError, "BNP Paribas is temporarily unavailable"),
            ],
            SidecarBank::Bricks => &[
                (InvalidCredentials, "Bricks rejected the e-mail or password"),
                (InvalidOtp, "Bricks rejected the verification code"),
                (
                    AuthAttemptExpired,
                    "This Bricks sign-in attempt expired. Start again.",
                ),
                (SessionExpired, "The Bricks session expired"),
                (
                    CaptchaBlocked,
                    "Bricks asked for a browser check Picsou cannot pass, try again later",
                ),
                (
                    MfaTypeUnsupported,
                    "Bricks asks for an authenticator-app code, which Picsou does not support",
                ),
                (
                    RateLimited,
                    "Bricks delayed further attempts, try again later",
                ),
                (
                    InvalidSessionState,
                    "The stored Bricks session is unreadable",
                ),
                (
                    PortfolioIncomplete,
                    "Bricks returned contracts that do not add up to its portfolio total",
                ),
                (UpstreamFormatChanged, "The Bricks data format changed"),
                (InvalidData, "Bricks returned invalid portfolio data"),
                (UpstreamUnavailable, "Bricks is temporarily unavailable"),
                (InternalError, "Bricks is temporarily unavailable"),
            ],
            SidecarBank::SocieteGenerale => &[
                (
                    SessionExpired,
                    "The Société Générale session expired, reconnect to resume syncing",
                ),
                (
                    InvalidSessionState,
                    "The stored Société Générale session is unusable",
                ),
                (
                    InvalidCredentials,
                    "Société Générale refused the client number or the code",
                ),
                (
                    KeypadChanged,
                    "Société Générale changed its keypad. Nothing was sent.",
                ),
                (
                    MfaTypeUnsupported,
                    "Société Générale did not offer the validation in its app",
                ),
                (
                    AppValidationTimeout,
                    "The sign-in was not approved in the SG app in time",
                ),
                (
                    AppValidationCancelled,
                    "The sign-in was not approved in the SG app",
                ),
                (
                    AuthAttemptExpired,
                    "This Société Générale sign-in attempt expired. Start again.",
                ),
                (
                    RateLimited,
                    "Société Générale blocked further attempts, try again tomorrow",
                ),
                (
                    ActionRequired,
                    "Société Générale asks for an action on its website before Picsou can sign in",
                ),
                (
                    PortfolioIncomplete,
                    "Société Générale returned an incomplete portfolio",
                ),
                (
                    UpstreamFormatChanged,
                    "The Société Générale data format changed",
                ),
                (
                    InvalidData,
                    "Société Générale returned invalid account data",
                ),
                (
                    UpstreamUnavailable,
                    "Société Générale is temporarily unavailable",
                ),
                (InternalError, "Société Générale is temporarily unavailable"),
            ],
            SidecarBank::BourseDirect => &[
                (InvalidCredentials, "Bourse Direct rejected the credentials"),
                (InvalidOtp, "Bourse Direct rejected the verification code"),
                (
                    AuthAttemptExpired,
                    "The Bourse Direct authentication attempt expired",
                ),
                (SessionExpired, "The Bourse Direct session expired"),
                (
                    PortfolioIncomplete,
                    "Bourse Direct returned an incomplete portfolio",
                ),
                (
                    UpstreamFormatChanged,
                    "The Bourse Direct website format changed",
                ),
                (InvalidData, "Bourse Direct returned invalid portfolio data"),
                (
                    UpstreamUnavailable,
                    "Bourse Direct is temporarily unavailable",
                ),
                (InternalError, "Bourse Direct is temporarily unavailable"),
            ],
            SidecarBank::Bourso => &[
                (
                    InvalidCredentials,
                    "BoursoBank rejected the customer number or password",
                ),
                (
                    FraudAckRequired,
                    "BoursoBank needs you to log in on their website and validate the fraud-prevention notice once, then retry",
                ),
                (
                    IdentitySelectionUnsupported,
                    "BoursoBank lists several identities on this access and Picsou could not pick the personal one",
                ),
                (
                    MfaTypeUnsupported,
                    "BoursoBank asked for an SMS or e-mail code, which Picsou cannot handle. Switch your BoursoBank security settings to app validation.",
                ),
                (
                    AppValidationTimeout,
                    "The BoursoBank app validation was not confirmed in time",
                ),
                (
                    AuthAttemptExpired,
                    "The BoursoBank authentication attempt expired",
                ),
                (SessionExpired, "The BoursoBank session expired"),
                (
                    PortfolioIncomplete,
                    "BoursoBank returned an incomplete portfolio",
                ),
                (
                    UpstreamFormatChanged,
                    "The BoursoBank website format changed",
                ),
                (InvalidData, "BoursoBank returned invalid account data"),
                (UpstreamUnavailable, "BoursoBank is temporarily unavailable"),
                (InternalError, "BoursoBank is temporarily unavailable"),
            ],
            SidecarBank::CaisseEpargne => &[
                (SessionExpired, "The Caisse d'Epargne session expired"),
                (
                    InvalidSessionState,
                    "The stored Caisse d'Epargne session is unusable",
                ),
                (
                    InvalidCredentials,
                    "Caisse d'Epargne refused the identifier or password",
                ),
                (
                    KeypadExpired,
                    "The Caisse d'Epargne keypad expired. Start again.",
                ),
                (
                    InvalidPositions,
                    "The keypad choice is not valid. Start again.",
                ),
                (
                    KeypadChanged,
                    "Caisse d'Epargne changed its login page. Nothing was sent.",
                ),
                (
                    AppValidationTimeout,
                    "The sign-in was not approved in Sécur'Pass in time",
                ),
                (
                    AuthAttemptExpired,
                    "This Caisse d'Epargne sign-in attempt expired. Start again.",
                ),
                (
                    UpstreamFormatChanged,
                    "The Caisse d'Epargne data format changed",
                ),
                (
                    UpstreamUnavailable,
                    "Caisse d'Epargne is temporarily unavailable",
                ),
                (InternalError, "Caisse d'Epargne is temporarily unavailable"),
            ],
            SidecarBank::Lbp => &[
                (SessionExpired, "The La Banque Postale session expired"),
                (
                    InvalidSessionState,
                    "The stored La Banque Postale session is unusable",
                ),
                (
                    InvalidCredentials,
                    "La Banque Postale refused the identifier or password",
                ),
                (
                    KeypadExpired,
                    "The La Banque Postale keypad expired. Start again.",
                ),
                (
                    InvalidPositions,
                    "The keypad choice is not valid. Start again.",
                ),
                (
                    KeypadChanged,
                    "La Banque Postale changed its login page. Nothing was sent.",
                ),
                (
                    AppValidationTimeout,
                    "The sign-in was not approved in the mobile app in time",
                ),
                (
                    AuthAttemptExpired,
                    "This La Banque Postale sign-in attempt expired. Start again.",
                ),
                (
                    UpstreamFormatChanged,
                    "The La Banque Postale data format changed",
                ),
                (
                    UpstreamUnavailable,
                    "La Banque Postale is temporarily unavailable",
                ),
                (
                    InternalError,
                    "La Banque Postale is temporarily unavailable",
                ),
            ],
            SidecarBank::Cic => &[
                (
                    InvalidCredentials,
                    "CIC rejected the customer number or password, or locked the access",
                ),
                (
                    ActionRequired,
                    "CIC refused the login without a reason Picsou can read, or needs a step on their website (terms to accept, contact details). Log in there once to see why, then retry",
                ),
                (
                    MfaTypeUnsupported,
                    "CIC asked for a Digipass or Safetrans, which Picsou cannot handle. Switch your security settings to mobile confirmation or SMS.",
                ),
                (InvalidOtp, "CIC rejected the SMS code"),
                (
                    AppValidationTimeout,
                    "The mobile confirmation was not approved in time",
                ),
                (
                    AppValidationCancelled,
                    "The mobile confirmation was refused in the app",
                ),
                (AuthAttemptExpired, "The CIC authentication attempt expired"),
                (SessionExpired, "The CIC session expired"),
                (
                    PortfolioIncomplete,
                    "CIC returned an incomplete account list",
                ),
                (UpstreamFormatChanged, "The CIC website format changed"),
                (InvalidData, "CIC returned invalid account data"),
                (UpstreamUnavailable, "CIC is temporarily unavailable"),
                (InternalError, "CIC is temporarily unavailable"),
            ],
            SidecarBank::Cmes => &[
                (
                    InvalidCredentials,
                    "Crédit Mutuel Épargne Salariale rejected the login or password, or locked the access",
                ),
                (
                    ActionRequired,
                    "Crédit Mutuel Épargne Salariale refused the login without a reason Picsou can read, or needs a step on their website (terms to accept, contact details). Log in there once to see why, then retry",
                ),
                (
                    MfaTypeUnsupported,
                    "Crédit Mutuel Épargne Salariale asked for a Digipass or Safetrans, which Picsou cannot handle. Switch your security settings to mobile confirmation or SMS.",
                ),
                (
                    InvalidOtp,
                    "Crédit Mutuel Épargne Salariale rejected the SMS code",
                ),
                (
                    AppValidationTimeout,
                    "The mobile confirmation was not approved in time",
                ),
                (
                    AppValidationCancelled,
                    "The mobile confirmation was refused in the app",
                ),
                (
                    AuthAttemptExpired,
                    "The Crédit Mutuel Épargne Salariale authentication attempt expired",
                ),
                (
                    SessionExpired,
                    "The Crédit Mutuel Épargne Salariale session expired",
                ),
                (
                    PortfolioIncomplete,
                    "Crédit Mutuel Épargne Salariale returned incomplete plans",
                ),
                (
                    UpstreamFormatChanged,
                    "The Crédit Mutuel Épargne Salariale website format changed",
                ),
                (
                    InvalidData,
                    "Crédit Mutuel Épargne Salariale returned invalid plan data",
                ),
                (
                    UpstreamUnavailable,
                    "Crédit Mutuel Épargne Salariale is temporarily unavailable",
                ),
                (
                    InternalError,
                    "Crédit Mutuel Épargne Salariale is temporarily unavailable",
                ),
            ],
            SidecarBank::Corum => &[
                (InvalidCredentials, "CORUM rejected the credentials"),
                (SessionExpired, "The CORUM session expired"),
                (
                    MultipleContracts,
                    "This CORUM login holds more than one real-estate contract",
                ),
                (
                    PortfolioIncomplete,
                    "CORUM returned an incomplete portfolio",
                ),
                (UpstreamFormatChanged, "The CORUM website format changed"),
                (InvalidData, "CORUM returned invalid portfolio data"),
                (UpstreamUnavailable, "CORUM is temporarily unavailable"),
                (InternalError, "CORUM is temporarily unavailable"),
            ],
            SidecarBank::Fortuneo => &[
                (InvalidCredentials, "Fortuneo rejected the credentials"),
                (InvalidOtp, "Fortuneo rejected the verification code"),
                (
                    AuthAttemptExpired,
                    "The Fortuneo authentication attempt expired",
                ),
                (SessionExpired, "The Fortuneo session expired"),
                (
                    InvestorProfileRequired,
                    "Fortuneo requires the investor profile to be handled",
                ),
                (
                    PortfolioIncomplete,
                    "Fortuneo returned an incomplete portfolio",
                ),
                (UpstreamFormatChanged, "The Fortuneo website format changed"),
                (InvalidData, "Fortuneo returned invalid portfolio data"),
                (UpstreamUnavailable, "Fortuneo is temporarily unavailable"),
                (InternalError, "Fortuneo is temporarily unavailable"),
            ],
            SidecarBank::Linxea => &[
                (
                    InvalidCredentials,
                    "Linxea rejected the identifier or password",
                ),
                (
                    MfaTypeUnsupported,
                    "Linxea asked for a second factor other than the e-mail code",
                ),
                (InvalidOtp, "Linxea rejected the e-mail code"),
                (
                    RateLimited,
                    "Linxea blocked further attempts, try again later",
                ),
                (
                    AuthAttemptExpired,
                    "The Linxea authentication attempt expired",
                ),
                (
                    SessionExpired,
                    "The Linxea session expired, reconnect to resume syncing",
                ),
                (PortfolioIncomplete, "Linxea returned incomplete contracts"),
                (UpstreamFormatChanged, "The Linxea website format changed"),
                (InvalidData, "Linxea returned invalid contract data"),
                (UpstreamUnavailable, "Linxea is temporarily unavailable"),
                (InternalError, "Linxea is temporarily unavailable"),
            ],
            SidecarBank::Natixis => &[
                (
                    InvalidCredentials,
                    "Natixis Interépargne rejected the e-mail or password",
                ),
                (
                    MfaTypeUnsupported,
                    "Natixis Interépargne only offers passkey login or an unsupported second factor for this account",
                ),
                (
                    InvalidOtp,
                    "Natixis Interépargne rejected the verification code",
                ),
                (
                    RateLimited,
                    "Natixis Interépargne blocked further attempts, try again later",
                ),
                (
                    AuthAttemptExpired,
                    "The Natixis Interépargne authentication attempt expired",
                ),
                (
                    SessionExpired,
                    "The Natixis Interépargne session expired, reconnect to resume syncing",
                ),
                (
                    PortfolioIncomplete,
                    "Natixis Interépargne returned incomplete savings plans",
                ),
                (
                    UpstreamFormatChanged,
                    "The Natixis Interépargne website format changed",
                ),
                (
                    InvalidData,
                    "Natixis Interépargne returned invalid savings plan data",
                ),
                (
                    UpstreamUnavailable,
                    "Natixis Interépargne is temporarily unavailable",
                ),
                (
                    InternalError,
                    "Natixis Interépargne is temporarily unavailable",
                ),
            ],
            SidecarBank::PremiereBrique => &[
                (
                    InvalidCredentials,
                    "La Première Brique rejected the e-mail or the password",
                ),
                (SessionExpired, "The La Première Brique session expired"),
                (
                    CaptchaBlocked,
                    "La Première Brique's reCAPTCHA refused the sign-in, try again later",
                ),
                (
                    RateLimited,
                    "La Première Brique is rate-limiting requests, try again later",
                ),
                (
                    InvalidSessionState,
                    "The stored La Première Brique session is unusable",
                ),
                (
                    PortfolioIncomplete,
                    "La Première Brique's loans and schedule disagree",
                ),
                (
                    UpstreamFormatChanged,
                    "The La Première Brique website format changed",
                ),
                (
                    UpstreamUnavailable,
                    "La Première Brique is temporarily unavailable",
                ),
                (InvalidData, "La Première Brique returned invalid loan data"),
                (
                    InternalError,
                    "La Première Brique is temporarily unavailable",
                ),
            ],
            SidecarBank::Sofidy => &[
                (
                    InvalidCredentials,
                    "Sofidy rejected the associate code or the password",
                ),
                (MfaInvalid, "Sofidy rejected the verification code"),
                (
                    FirstVisitPending,
                    "Finish your first visit on the Sofidy client space first",
                ),
                (
                    EmailUnreachable,
                    "No e-mail address is attached to this Sofidy account",
                ),
                (AccountInactive, "This Sofidy account is inactive"),
                (
                    RateLimited,
                    "Sofidy is rate-limiting this login, try again later",
                ),
                (
                    AuthAttemptExpired,
                    "The Sofidy authentication attempt expired",
                ),
                (SessionExpired, "The Sofidy session expired"),
                (
                    PortfolioIncomplete,
                    "Sofidy returned an incomplete portfolio",
                ),
                (UpstreamFormatChanged, "The Sofidy website format changed"),
                (InvalidData, "Sofidy returned invalid portfolio data"),
                (UpstreamUnavailable, "Sofidy is temporarily unavailable"),
                (InternalError, "Sofidy is temporarily unavailable"),
            ],
            SidecarBank::TradeRepublic => &[
                (
                    InvalidCredentials,
                    "Trade Republic rejected the phone number or PIN",
                ),
                (InvalidOtp, "Trade Republic rejected the verification code"),
                (
                    AppValidationTimeout,
                    "The Trade Republic app confirmation was not given in time",
                ),
                (
                    AppValidationCancelled,
                    "The Trade Republic app confirmation was refused",
                ),
                (
                    AuthAttemptExpired,
                    "The Trade Republic authentication attempt expired",
                ),
                (SessionExpired, "The Trade Republic session expired"),
                (
                    InvalidSessionState,
                    "The stored Trade Republic session is unusable",
                ),
                (
                    RateLimited,
                    "Trade Republic is rate-limiting this login, try again later",
                ),
                (
                    UpstreamFormatChanged,
                    "The Trade Republic API format changed",
                ),
                (InvalidData, "Trade Republic returned invalid account data"),
                (
                    UpstreamUnavailable,
                    "Trade Republic is temporarily unavailable",
                ),
                (InternalError, "Trade Republic is temporarily unavailable"),
            ],
            // The contract's own set. The connector's name is not known here: the app puts it
            // in the sentence it shows.
            SidecarBank::External => &[
                (
                    InvalidCredentials,
                    "The connector's provider rejected the login",
                ),
                (
                    InvalidOtp,
                    "The connector's provider rejected the verification code",
                ),
                (
                    AppValidationTimeout,
                    "The confirmation in the provider's app was not given in time",
                ),
                (
                    AppValidationCancelled,
                    "The confirmation in the provider's app was refused",
                ),
                (
                    MfaTypeUnsupported,
                    "The provider asked for a second factor the connector cannot drive",
                ),
                (AuthAttemptExpired, "The authentication attempt expired"),
                (
                    ActionRequired,
                    "The provider asks for something only the member can accept on its site",
                ),
                (
                    CaptchaBlocked,
                    "A captcha stopped the sign-in, try again later",
                ),
                (
                    RateLimited,
                    "The provider is rate-limiting requests, try again later",
                ),
                (SessionExpired, "The connector's session expired"),
                (
                    InvalidSessionState,
                    "The stored connector session is unusable",
                ),
                (
                    PortfolioIncomplete,
                    "The connector could not read everything",
                ),
                (
                    UpstreamFormatChanged,
                    "The provider's website or API format changed",
                ),
                (
                    InvalidData,
                    "The connector returned data outside the contract",
                ),
                (
                    UpstreamUnavailable,
                    "The connector or its provider is temporarily unavailable",
                ),
                (InternalError, "The connector is temporarily unavailable"),
            ],
        }
    }
}

impl fmt::Display for SidecarBank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SidecarBank {
    type Err = UnknownVariant;

    fn from_str(value: &str) -> Result<Self, UnknownVariant> {
        SidecarBank::ALL
            .iter()
            .copied()
            .chain([SidecarBank::External])
            .find(|bank| bank.as_str() == value)
            .ok_or_else(|| UnknownVariant {
                kind: "SidecarBank",
                value: value.to_owned(),
            })
    }
}

/// A bank-sidecar transaction in the common shape used by cash-account importers. Every field may
/// be absent; importers skip a row without date or amount.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidecarTransaction {
    pub external_id: Option<String>,
    pub date: Option<NaiveDate>,
    pub description: Option<String>,
    pub amount: Option<Decimal>,
    pub counterparty: Option<String>,
    pub kind: Option<String>,
    /// The leg's own currency when the sidecar reports one; None means the account's. A Revolut
    /// exchange leg can be in another currency than the pocket it is listed on.
    pub currency: Option<String>,
}

/// The outcome of syncing one source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SyncStatus {
    Synced,
    Queued,
    SkippedNotConnected,
    NeedsReauth,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSyncResult {
    pub source: String,
    pub status: SyncStatus,
    pub message: String,
}

impl SourceSyncResult {
    /// Classifies a failed sync of `source` from the SyncException's `code` and `message`,
    /// recognizing only provider-defined authentication or session signals. The provider message
    /// never reaches the result.
    pub fn from_sync_exception(source: &str, code: Option<&str>, message: Option<&str>) -> Self {
        let needs_reauth = match source {
            "trade-republic" if code.is_none() => message == Some("AUTHENTICATION_ERROR"),
            "revolut" => {
                code == Some("SESSION_EXPIRED")
                    || (code.is_none() && message == Some("SESSION_EXPIRED"))
            }
            "louve" => matches!(code, Some("SESSION_EXPIRED" | "INVALID_SESSION_STATE")),
            "ibkr" | "simplefin" | "wise" => code == Some("SESSION_EXPIRED"),
            _ => SidecarBank::from_source(source).is_some_and(|bank| {
                bank.parse(code)
                    .is_some_and(|error| bank.needs_reauth(error))
            }),
        };
        let (status, message) = if needs_reauth {
            (SyncStatus::NeedsReauth, "Reauthentication required")
        } else {
            (SyncStatus::Failed, "Sync failed")
        };
        Self {
            source: source.to_owned(),
            status,
            message: message.to_owned(),
        }
    }
}
