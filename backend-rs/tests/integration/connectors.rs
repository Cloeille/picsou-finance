//! Integration tests of the connectors module: one file per bank, the shared sidecar layer in
//! `sidecar`, fixtures in `support`.

pub mod support;

mod amex;
pub(crate) mod amex_remote;
mod amundi;
mod banque_populaire;
mod bnp;
mod bourse_direct;
mod bourso;
mod bricks;
mod caisse_epargne;
mod cic;
mod cmes;
mod corum;
mod degiro;
mod euro_info;
mod external;
mod external_accounts;
mod external_connection;
mod external_sync;
mod fortuneo;
mod lbp;
mod natixis;
mod premiere_brique;
mod removal;
mod revolut;
mod revolut_remote;
mod sg;
mod sidecar;
mod sofidy;
mod trade_republic;
