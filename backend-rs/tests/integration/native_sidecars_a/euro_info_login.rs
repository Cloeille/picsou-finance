//! How the shared Euro-Information login (CIC, Crédit Mutuel, Crédit Mutuel Épargne Salariale)
//! reads a login the bank refused. A refusal the connector cannot name must never read as a
//! changed site format, and the bank's own words, and the reason for any format change, must
//! reach the log, personal details masked.

use std::io;
use std::sync::{Arc, LazyLock, Mutex};

use http::{Method, StatusCode};
use picsou::native_sidecars::NativeSidecar;
use picsou::native_sidecars::cic::{self, NativeCic};
use picsou::native_sidecars::cmes::{self, NativeCmes};
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const LOGIN_FORM: &str = r#"<form method="post" autocomplete="off" name="bloc_ident" id="bloc_ident">
  <input type="text" name="_cm_user" value="" />
  <input type="hidden" name="flag" value="password">
  <input type="hidden" name="_charset_">
  <input type="password" name="_cm_pwd" />
</form>"#;

fn login_page(banner: &str) -> String {
    format!("<html><body>{banner}{LOGIN_FORM}</body></html>")
}

fn banner(kind: &str, text: &str) -> String {
    format!(r#"<div class="blocmsg {kind}"><p>{text}</p></div>"#)
}

#[derive(Clone, Default)]
pub(super) struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl io::Write for LogBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        io::Write::write(&mut *self.0.lock().expect("log lock"), bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl LogBuffer {
    pub(super) fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("log lock")).into_owned()
    }
}

/// With a single dispatcher registered, tracing-core works out a log line's interest from the
/// thread that reaches it first: a test running in parallel without a subscriber would cache
/// "never" for everyone. A second dispatcher, kept for the whole run, makes every interest account
/// for the subscriber set here.
static SECOND_DISPATCHER: LazyLock<tracing::Dispatch> =
    LazyLock::new(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));

pub(super) fn capture_logs() -> (LogBuffer, tracing::subscriber::DefaultGuard) {
    LazyLock::force(&SECOND_DISPATCHER);
    let logs = LogBuffer::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    (logs, tracing::subscriber::set_default(subscriber))
}

/// A bank whose login page shows `notice` on a GET, with a lock banner when asked for
/// `?e=locked`, and that answers the login POST with `answer`.
async fn bank(login_path: &str, notice: &str, answer: ResponseTemplate) -> MockServer {
    let bank = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(login_path))
        .and(query_param("e", "locked"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(login_page(&banner(
                "err",
                "Votre accès est bloqué suite à de trop nombreuses tentatives.",
            ))),
        )
        .with_priority(1)
        .mount(&bank)
        .await;
    Mock::given(method("GET"))
        .and(path(login_path))
        .respond_with(ResponseTemplate::new(200).set_body_string(login_page(notice)))
        .mount(&bank)
        .await;
    Mock::given(method("POST"))
        .and(path(login_path))
        .respond_with(answer)
        .mount(&bank)
        .await;
    bank
}

async fn cic_login(answer: ResponseTemplate) -> (StatusCode, String) {
    cic_login_as("12345678", "", answer).await
}

/// A CIC login as `login`, on a login page that shows `notice`.
async fn cic_login_as(login: &str, notice: &str, answer: ResponseTemplate) -> (StatusCode, String) {
    cic_login_with(login, "Secret-Pass", notice, answer).await
}

async fn cic_login_with(
    login: &str,
    password: &str,
    notice: &str,
    answer: ResponseTemplate,
) -> (StatusCode, String) {
    let bank = bank(cic::LOGIN_PATH, notice, answer).await;
    let sidecar = NativeCic::with_site(cic::default_site(&bank.uri()));
    let err = sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": login, "password": password}),
        )
        .await
        .unwrap_err();
    (err.status, err.detail)
}

fn page(html: String) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_string(html)
}

fn back_to_login(query: &str) -> ResponseTemplate {
    ResponseTemplate::new(302).insert_header("location", format!("{}{query}", cic::LOGIN_PATH))
}

#[tokio::test]
async fn each_refused_login_reads_as_what_the_bank_said() {
    let unauthorized = StatusCode::UNAUTHORIZED;
    for (case, answer, expected) in [
        (
            "wrong password banner",
            page(login_page(&banner(
                "err",
                "Votre identifiant ou mot de passe est incorrect.",
            ))),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "locked access banner",
            page(login_page(&banner(
                "err",
                "Votre accès est bloqué suite à de trop nombreuses tentatives.",
            ))),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "standing notice above the wrong-password banner",
            page(login_page(&format!(
                "{}{}",
                banner("alerte", "Attention aux tentatives de fraude."),
                banner("err", "Votre identifiant ou mot de passe est incorrect.")
            ))),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "banner the connector does not know",
            page(login_page(&banner(
                "alerte",
                "Pour des raisons de sécurité, contactez votre conseiller.",
            ))),
            (unauthorized, "ACTION_REQUIRED"),
        ),
        (
            "a card said blocked below the refusal",
            page(login_page(&format!(
                "{}{}",
                banner("err", "Acceptez les nouvelles conditions."),
                banner("alerte", "Votre carte est bloquée.")
            ))),
            (unauthorized, "ACTION_REQUIRED"),
        ),
        (
            "locked access below another notice",
            page(login_page(&format!(
                "{}{}",
                banner("alerte", "Attention aux tentatives de fraude."),
                banner("err", "Votre accès est bloqué.")
            ))),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "locked account below another notice",
            page(login_page(&format!(
                "{}{}",
                banner("alerte", "Attention aux tentatives de fraude."),
                banner("err", "Votre compte est bloqué.")
            ))),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "account locked next to a card, below another notice",
            page(login_page(&format!(
                "{}{}",
                banner("alerte", "Attention aux tentatives de fraude."),
                banner(
                    "err",
                    "Votre carte est bloquée. Votre compte est bloqué suite à des opérations inhabituelles."
                )
            ))),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "transfers said blocked below the refusal",
            page(login_page(&format!(
                "{}{}",
                banner("err", "Acceptez les nouvelles conditions."),
                banner(
                    "alerte",
                    "Les virements depuis votre compte sont bloqués. Nous avons bloqué votre carte."
                )
            ))),
            (unauthorized, "ACTION_REQUIRED"),
        ),
        (
            "wrong password in a block nested in the banner",
            page(login_page(&format!(
                "<div class=\"page\">{}",
                banner(
                    "err",
                    "<div><b>Erreur</b> : votre mot de passe est faux.</div>"
                )
            ))),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "wrong password said outside an error banner",
            page(login_page(
                "<p>Votre code d'accès est inconnu ou votre mot de passe est faux.</p>",
            )),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "wrong password said after an apostrophe in an unquoted attribute",
            page(login_page(
                "<img alt=l'aide><p>Votre code d'accès est inconnu ou votre mot de passe est faux.</p>",
            )),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "a card said blocked outside an error banner",
            page(login_page("<p>Une carte bloquée ? Faites opposition.</p>")),
            (unauthorized, "ACTION_REQUIRED"),
        ),
        (
            "login form shown again without a reason",
            page(login_page("")),
            (unauthorized, "ACTION_REQUIRED"),
        ),
        (
            "sent back to the login form without a reason",
            back_to_login(""),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "sent back to the login form of a locked access",
            back_to_login("?e=locked"),
            (unauthorized, "INVALID_CREDENTIALS"),
        ),
        (
            "a page that is not the login form",
            page("<html><body><p>Maintenance</p></body></html>".to_owned()),
            (StatusCode::BAD_GATEWAY, "UPSTREAM_FORMAT_CHANGED"),
        ),
    ] {
        let (status, detail) = cic_login(answer).await;
        assert_eq!((status, detail.as_str()), expected, "{case}");
    }
}

#[tokio::test]
async fn a_refusal_split_by_a_tag_is_read_whole_even_if_the_login_page_shows_a_piece_of_it() {
    let label = "<label>Mot de passe</label>";
    for (refusal, expected) in [
        ("<p><b>Mot de passe</b> est faux</p>", "INVALID_CREDENTIALS"),
        (
            "<p>Votre <b>mot de passe</b> est faux</p>",
            "INVALID_CREDENTIALS",
        ),
        (
            "<p><code>Mot de passe</code> est faux</p>",
            "INVALID_CREDENTIALS",
        ),
        ("<p><b>Mot de passe</b> à changer</p>", "ACTION_REQUIRED"),
    ] {
        let answer = page(login_page(&format!("{label}{refusal}")));
        let (status, detail) = cic_login_as("12345678", label, answer).await;
        assert_eq!(
            (status, detail.as_str()),
            (StatusCode::UNAUTHORIZED, expected),
            "{refusal}"
        );
    }
}

#[tokio::test]
async fn a_split_refusal_the_login_page_carries_hidden_still_counts() {
    let hidden = "<p hidden><b>Mot de passe</b> est faux</p>";
    let answer = page(login_page("<p><b>Mot de passe</b> est faux</p>"));
    let (status, detail) = cic_login_as("12345678", hidden, answer).await;
    assert_eq!(
        (status, detail.as_str()),
        (StatusCode::UNAUTHORIZED, "INVALID_CREDENTIALS")
    );
}

#[tokio::test]
async fn a_menu_that_only_reads_as_a_refusal_end_to_end_does_not_forget_the_password() {
    let access = "<a>Problème d'accès</a>";
    let locked = "<a>Bloqué à l'étranger ?</a>";
    for (known, refused) in [
        (format!("{access}{locked}"), format!("{access}{locked}")),
        (
            format!("{access}{locked}"),
            format!("{access}{locked}<a>Retour</a>"),
        ),
        (locked.to_owned(), format!("{access}{locked}")),
    ] {
        let answer = page(login_page(&refused));
        let (status, detail) = cic_login_as("12345678", &known, answer).await;
        assert_eq!(
            (status, detail.as_str()),
            (StatusCode::UNAUTHORIZED, "ACTION_REQUIRED"),
            "{refused}"
        );
    }
}

#[tokio::test]
async fn an_empty_banner_does_not_hide_the_refusal_below_it() {
    let icon = r#"<div class="blocmsg alerte"><i class="icon"></i></div>"#;
    let locked = banner("err", "Votre compte est bloqué.");
    for (content, expected) in [
        (format!("{icon}{locked}"), "INVALID_CREDENTIALS"),
        (icon.to_owned(), "ACTION_REQUIRED"),
    ] {
        let (status, detail) = cic_login(page(login_page(&content))).await;
        assert_eq!(
            (status, detail.as_str()),
            (StatusCode::UNAUTHORIZED, expected),
            "{content}"
        );
    }
}

/// A notice the login page always shows is not why a login was refused: the refusal reads as if
/// it were not there.
#[tokio::test]
async fn a_standing_notice_on_the_login_page_is_not_the_refusal() {
    let notice = banner(
        "alerte",
        "Votre accès sera bloqué après trois essais : restez vigilant.",
    );
    let unauthorized = StatusCode::UNAUTHORIZED;
    for (case, answer, expected) in [
        (
            "wrong password said outside a banner",
            page(login_page(&format!(
                "{notice}<p>Votre code d'accès est inconnu ou votre mot de passe est faux.</p>"
            ))),
            "INVALID_CREDENTIALS",
        ),
        (
            "a refusal the connector does not know",
            page(login_page(&format!(
                "{notice}{}",
                banner(
                    "alerte",
                    "Acceptez les nouvelles conditions sur notre site."
                )
            ))),
            "ACTION_REQUIRED",
        ),
        (
            "login form shown again",
            page(login_page(&notice)),
            "ACTION_REQUIRED",
        ),
        (
            "sent back to the login form",
            back_to_login(""),
            "INVALID_CREDENTIALS",
        ),
    ] {
        let (status, detail) = cic_login_as("12345678", &notice, answer).await;
        assert_eq!(
            (status, detail.as_str()),
            (unauthorized, expected),
            "{case}"
        );
    }

    // A lock the login page already shows, a remembered device naming the customer, is still why,
    // here on a page without the login form.
    let locked = banner(
        "err",
        "Votre accès est bloqué suite à de trop nombreuses tentatives.",
    );
    let (status, detail) = cic_login_as(
        "12345678",
        &locked,
        page(format!("<html><body>{locked}</body></html>")),
    )
    .await;
    assert_eq!(
        (status, detail.as_str()),
        (unauthorized, "INVALID_CREDENTIALS"),
        "lock already shown"
    );

    // A wrong-password message the login page carries hidden, shown once the login is refused.
    let hidden = r#"<p style="display:none">Votre identifiant ou mot de passe est incorrect.</p>"#;
    let shown = "<p>Votre identifiant ou mot de passe est incorrect.</p>";
    let (status, detail) = cic_login_as("12345678", hidden, page(login_page(shown))).await;
    assert_eq!(
        (status, detail.as_str()),
        (unauthorized, "INVALID_CREDENTIALS"),
        "message hidden on the login page"
    );
}

#[tokio::test]
async fn the_epargne_salariale_login_shown_again_is_a_refusal_not_a_format_change() {
    let bank = bank(cmes::LOGIN_PATH, "", page(login_page(""))).await;
    let sidecar = NativeCmes::with_site(cmes::default_site(&bank.uri()));

    let err = sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret"}),
        )
        .await
        .unwrap_err();

    assert_eq!(
        (err.status, err.detail.as_str()),
        (StatusCode::UNAUTHORIZED, "ACTION_REQUIRED")
    );
}

#[tokio::test]
async fn a_typed_value_split_by_markup_withholds_the_message() {
    let (logs, _capture) = capture_logs();

    // The login echoed across two segments of the bare form.
    cic_login_as(
        "jeandupont",
        "",
        page(login_page("<p>Identifiant jean<b>dupont</b> inconnu.</p>")),
    )
    .await;
    // The password echoed across inline tags inside the error banner.
    cic_login_with(
        "12345678",
        "Secret-Pass",
        "",
        page(login_page(&banner(
            "alerte",
            "Mot de passe sec<b>ret-Pa</b>ss suspendu.",
        ))),
    )
    .await;

    let text = logs.text().to_lowercase();
    assert_eq!(text.matches("[withheld]").count(), 2, "{text}");
    for fragment in ["dupont", "ret-pa", "sec ret"] {
        assert!(!text.contains(fragment), "{text}");
    }
}

#[tokio::test]
async fn the_bank_message_reaches_the_log_with_its_personal_details_masked() {
    let (logs, _capture) = capture_logs();

    cic_login(page(login_page(&banner(
        "alerte",
        "L'accès 87654321 est suspendu. Écrivez à jean.dupont@example.org.",
    ))))
    .await;
    cic_login(page(login_page(
        r#"<p class="ei_msg">Identifiant 87654321 inconnu, écrivez à jean.dupont@example.org.</p>"#,
    )))
    .await;
    cic_login(page(
        "<html><body><p>Maintenance</p></body></html>".to_owned(),
    ))
    .await;
    // The login, typed with stray spaces, and the password echoed in the text; a value holding a
    // `>`; a script that never closes.
    cic_login_as(
        " Jean  Dupont",
        "",
        page(login_page(
            r#"<p>Identifiant jean dupont inconnu.</p><p>Mot de passe secret-pass refusé.</p><input data-r="a>b" value="HIDDEN-VALUE"><script>var m = "HIDDEN-SCRIPT";"#,
        )),
    )
    .await;
    // A password too short to mask without showing where it is.
    cic_login_with(
        "12345678",
        "co",
        "",
        page(login_page("<p>Contactez votre conseiller.</p>")),
    )
    .await;

    let text = logs.text();
    assert!(
        text.contains("L'accès ######## est suspendu. Écrivez à [e-mail]"),
        "{text}"
    );
    assert!(
        !text.contains("87654321")
            && !text.contains("12345678")
            && !text.to_lowercase().contains("dupont"),
        "{text}"
    );
    assert!(!text.to_lowercase().contains("secret-pass"), "{text}");
    assert!(
        text.contains("new text: Identifiant [login] inconnu. | Mot de passe [password] refusé."),
        "{text}"
    );
    assert!(
        !text.contains("HIDDEN-VALUE") && !text.contains("HIDDEN-SCRIPT"),
        "{text}"
    );
    assert!(text.contains("new text: [withheld]"), "{text}");
    assert!(!text.contains("ntactez"), "{text}");
    assert!(
        text.contains(
            "login refused (ACTION_REQUIRED) without an error banner (the login form came back); \
             new text: Identifiant ######## inconnu, écrivez à [e-mail]"
        ),
        "{text}"
    );
    assert!(
        text.contains("Euro-Information site format changed: Login refused"),
        "{text}"
    );
}
