//! Restrict the private CA to the Groupama browser. The browser's own
//! connections to the bank keep their normal system trust store.
use anyhow::{Result, anyhow, ensure};
use reqwest::{Certificate, Client};
use url::{Host, Url};

use super::BANK;

pub(in crate::connectors) fn client(base: &str, ca: Option<&str>) -> Result<Client> {
    let url = Url::parse(base).map_err(|_| anyhow!("Invalid GROUPAMA_ES_AUTH_URL"))?;
    let local = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(name)) => name == "localhost" || name == BANK.service_name(),
        None => false,
    };
    ensure!(
        url.scheme() == "https" || (ca.is_none() && url.scheme() == "http" && local),
        "GROUPAMA_ES_AUTH_URL requires HTTPS outside local development and Compose, or whenever GROUPAMA_ES_CA_CERT is set"
    );
    let mut builder = crate::http_client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .https_only(url.scheme() == "https");
    if let Some(pem) = ca {
        let certs = Certificate::from_pem_bundle(pem.as_bytes())
            .map_err(|_| anyhow!("Invalid PEM in GROUPAMA_ES_CA_CERT"))?;
        ensure!(
            !certs.is_empty(),
            "Missing certificates in GROUPAMA_ES_CA_CERT"
        );
        builder = builder.tls_built_in_root_certs(false);
        for cert in certs {
            builder = builder.add_root_certificate(cert);
        }
    }
    builder
        .build()
        .map_err(|_| anyhow!("Could not configure Groupama TLS. Check GROUPAMA_ES_CA_CERT"))
}
