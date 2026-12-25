//! The bank sidecar controllers and the generic sidecar client (track T6). Each bank module
//! registers its controller's routes; `sidecar` holds what they share.

pub mod amex;
pub mod amundi;
pub mod banque_populaire;
pub mod bnp;
pub mod bourse_direct;
pub mod bourso;
pub mod bpce;
pub mod bricks;
pub mod caisse_epargne;
pub mod cic;
pub mod cmes;
pub mod corum;
pub mod degiro;
pub mod fortuneo;
pub mod groupama_es;
pub mod lbp;
pub mod linxea;
pub mod natixis;
pub mod premiere_brique;
pub mod revolut;
pub mod seams;
pub mod sg;
pub mod sidecar;
pub mod snapshot;
pub mod sofidy;
pub mod trade_republic;

use std::collections::HashMap;

use crate::db::Db;

use self::seams::Seams;
use self::sidecar::jobs::Jobs;
use self::sidecar::pending::PendingLogins;
use self::sidecar::removals::Removals;
use crate::AppState;
use crate::config::Config;
use crate::ledger::sidecar::SidecarBank;
use crate::native_sidecars::NativeSidecars;
use crate::routes::Routes;

pub fn register(routes: &mut Routes) {
    amex::register(routes);
    amundi::register(routes);
    banque_populaire::register(routes);
    bnp::register(routes);
    bourse_direct::register(routes);
    bourso::register(routes);
    bricks::register(routes);
    caisse_epargne::register(routes);
    cic::register(routes);
    cmes::register(routes);
    corum::register(routes);
    degiro::register(routes);
    fortuneo::register(routes);
    groupama_es::register(routes);
    lbp::register(routes);
    linxea::register(routes);
    natixis::register(routes);
    premiere_brique::register(routes);
    revolut::register(routes);
    sg::register(routes);
    sofidy::register(routes);
    trade_republic::register(routes);
}

/// The connectors' shared state, held by AppState as state.connectors.
pub struct Connectors {
    bases: HashMap<&'static str, String>,
    api_key: Option<String>,
    sidecar_http: reqwest::Client,
    groupama_es_http: reqwest::Client,
    pub jobs: Jobs,
    pub seams: Seams,
    /// The connections members removed, for the banks that keep no record of their own.
    pub removals: Removals,
    /// CMES and CIC logins waiting for their second factor.
    pub cmes_logins: PendingLogins,
    pub cic_logins: PendingLogins,
    /// Groupama and Natixis logins waiting for their code (no credentials are kept).
    pub groupama_es_logins: PendingLogins,
    pub(crate) groupama_es_removals: groupama_es::PlanRemovals,
    pub natixis_logins: PendingLogins,
    /// Société Générale logins waiting for app approval (no credentials are kept).
    pub sg_logins: PendingLogins,
    /// Trade Republic's WebSocket endpoint and the login generations a disconnect bumps.
    pub trade_republic: trade_republic::Runtime,
    /// Native in-process sidecar implementations (dispatched when a bank URL is `native://...`).
    pub native: NativeSidecars,
}

impl Connectors {
    /// Validates every sidecar URL, so a deployment that would send credentials in cleartext over
    /// a network never starts.
    pub fn new(config: &Config, db: Db) -> anyhow::Result<Self> {
        let mut bases = HashMap::new();
        for (service, url) in &config.sidecars {
            let name = SidecarBank::ALL
                .iter()
                .find(|bank| bank.service_name() == *service)
                .map_or_else(|| sidecar_name(service), |bank| bank.label());
            let base = sidecar::base_url::validate(name, url).map_err(|message| {
                if *service == SidecarBank::GroupamaEs.service_name() {
                    anyhow::anyhow!("Invalid GROUPAMA_ES_AUTH_URL")
                } else {
                    anyhow::Error::msg(message)
                }
            })?;
            bases.insert(*service, base);
        }
        let groupama = bases
            .get(SidecarBank::GroupamaEs.service_name())
            .ok_or_else(|| anyhow::anyhow!("Missing GROUPAMA_ES_AUTH_URL"))?;
        let groupama_es_http =
            groupama_es::transport::client(groupama, config.groupama_es_ca_cert.as_deref())?;
        Ok(Self {
            bases,
            groupama_es_http,
            api_key: config.sidecar_api_key.clone(),
            // Only the configured endpoint may receive the sidecar key and request body.
            // Reuse a dedicated pool so provider calls keep their own redirect policy.
            sidecar_http: crate::http_client_builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            jobs: Jobs::default(),
            seams: Seams::new(db),
            removals: Removals::default(),
            cmes_logins: PendingLogins::default(),
            cic_logins: PendingLogins::default(),
            groupama_es_logins: PendingLogins::default(),
            groupama_es_removals: groupama_es::PlanRemovals::default(),
            natixis_logins: PendingLogins::default(),
            sg_logins: PendingLogins::default(),
            trade_republic: trade_republic::Runtime::default(),
            native: NativeSidecars::from_config(config),
        })
    }

    /// Health checks must verify the same server as sign-in and sync.
    pub(crate) fn sidecar_client(&self, service: &str) -> &reqwest::Client {
        if service == SidecarBank::GroupamaEs.service_name() {
            &self.groupama_es_http
        } else {
            &self.sidecar_http
        }
    }

    /// The validated base URL of a sidecar by its compose service name.
    pub fn base_url(&self, service: &str) -> &str {
        self.bases.get(service).map_or("", String::as_str)
    }

    /// APP_SIDECAR_API_KEY, trimmed; None when blank, so no empty header is ever sent.
    pub fn api_key(&self) -> Option<&str> {
        self.api_key.as_deref()
    }
}

fn sidecar_name(service: &str) -> &'static str {
    match service {
        "degiro-auth" => "DEGIRO",
        "revolut-auth" => "Revolut",
        _ => "connector",
    }
}

/// SidecarSyncRecovery, LbpSyncRecovery and NatixisSyncRecovery, for track T8 to run at startup:
/// every persisted QUEUED or RUNNING session becomes a retryable failure. A recovery that fails
/// aborts startup, since that session would block every later sync of its bank.
pub async fn recover_interrupted_syncs(state: &AppState) -> anyhow::Result<()> {
    amex::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("amex", e))?;
    amundi::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("amundi", e))?;
    banque_populaire::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("banque_populaire", e))?;
    bnp::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("bnp", e))?;
    bourse_direct::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("bourse_direct", e))?;
    bourso::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("bourso", e))?;
    bricks::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("bricks", e))?;
    caisse_epargne::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("caisse_epargne", e))?;
    cic::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("cic", e))?;
    cmes::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("cmes", e))?;
    corum::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("corum", e))?;
    fortuneo::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("fortuneo", e))?;
    groupama_es::template()
        .recover_interrupted(state)
        .await
        .map_err(|e| recovery_failed("groupama-es", e))?;
    trade_republic::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("trade_republic", e))?;
    lbp::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("lbp", e))?;
    linxea::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("linxea", e))?;
    natixis::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("natixis", e))?;
    sofidy::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("sofidy", e))?;
    premiere_brique::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("premiere_brique", e))?;
    sg::recover_interrupted_syncs(state)
        .await
        .map_err(|e| recovery_failed("sg", e))?;
    Ok(())
}

fn recovery_failed(bank: &str, error: sqlx::Error) -> anyhow::Error {
    tracing::error!("{bank} sync recovery failed; aborting application startup: {error}");
    anyhow::anyhow!("{bank} sync recovery failed: {error}")
}
