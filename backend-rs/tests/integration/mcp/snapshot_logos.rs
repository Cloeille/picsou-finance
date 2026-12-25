//! The logo a pushed snapshot gives a line (#1264): a PNG sent as bytes, checked and written
//! again. It is stored for a line no market quotes, counted and left out for a listed one.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use picsou::testing::TestApp;
use reqwest::StatusCode;
use serde_json::{Value, json};

use super::snapshot_hook::push;
use super::snapshot_lines::{LISTED, assert_each_is_refused, deal_code, fixture, portfolio};

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// A square PNG of one colour, in base64 as a snapshot sends it.
fn logo(side: u32, shade: u8) -> String {
    let image = image::RgbaImage::from_pixel(side, side, image::Rgba([shade, 120, 200, 255]));
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    STANDARD.encode(bytes)
}

/// A stored logo: its light image and its dark one.
type StoredLogo = (Option<Vec<u8>>, Option<Vec<u8>>);

async fn stored_logo(app: &TestApp, ticker: &str) -> Option<StoredLogo> {
    picsou::db::query_as("SELECT image, image_dark FROM instrument_logo WHERE ticker = $1")
        .bind(ticker)
        .fetch_optional(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_line_no_market_quotes_takes_the_logo_its_source_sends_and_a_listed_one_does_not() {
    let f = fixture().await;
    let light = logo(64, 10);
    let dark = logo(64, 240);
    let said = json!({"logo": light, "logoDark": dark});
    let of_the_listed = json!({"logo": light});
    let (status, answer) = push(&f.app, &f.key, &portfolio(said.clone(), of_the_listed)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let account = &answer["accounts"][0];
    let id = account["accountId"].as_i64().unwrap();
    assert_eq!(
        account["logos"],
        json!({"stored": 1, "unchanged": 0, "skippedListed": 1})
    );

    let code = deal_code(&f.app, id).await;
    let (image, image_dark) = stored_logo(&f.app, &code).await.expect("a logo");
    for bytes in [image.unwrap(), image_dark.unwrap()] {
        assert!(bytes.starts_with(&PNG_SIGNATURE));
    }
    // The listed instrument is every member's: the logo a source sends for it is not written.
    let of_the_listed_line = stored_logo(&f.app, LISTED).await;
    assert!(of_the_listed_line.is_none_or(|(image, _)| image.is_none()));

    // The logo is served as a PNG.
    let served = f
        .alice
        .get(&format!("/api/instrument-logos/{code}?variant=dark"))
        .send()
        .await;
    assert_eq!(served.status, StatusCode::OK);
    assert_eq!(served.header("content-type"), Some("image/png"));
    assert!(served.body.starts_with(&PNG_SIGNATURE));

    // The source sends no logo: the stored one stays, since absent never erases.
    let (_, answer) = push(&f.app, &f.key, &portfolio(json!({}), json!({}))).await;
    assert_eq!(answer["accounts"][0]["logos"], Value::Null);
    assert!(stored_logo(&f.app, &code).await.is_some());

    // The same logo sent again is known as unchanged.
    let (status, answer) = push(&f.app, &f.key, &portfolio(said, json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        answer["accounts"][0]["logos"],
        json!({"stored": 0, "unchanged": 1, "skippedListed": 0})
    );
}

#[tokio::test]
async fn a_dark_logo_left_out_stays_with_its_light_one_and_goes_with_another() {
    let f = fixture().await;
    let (first, second) = (logo(64, 10), logo(64, 90));
    let both = json!({"logo": first, "logoDark": logo(64, 240)});
    let (_, answer) = push(&f.app, &f.key, &portfolio(both, json!({}))).await;
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    let code = deal_code(&f.app, id).await;

    let (_, answer) = push(
        &f.app,
        &f.key,
        &portfolio(json!({"logo": first}), json!({})),
    )
    .await;
    assert_eq!(answer["accounts"][0]["logos"]["unchanged"], 1, "{answer}");
    assert!(stored_logo(&f.app, &code).await.unwrap().1.is_some());

    // The dark image was the first mark's: it does not stay beside another one.
    let (_, answer) = push(
        &f.app,
        &f.key,
        &portfolio(json!({"logo": second}), json!({})),
    )
    .await;
    assert_eq!(answer["accounts"][0]["logos"]["stored"], 1, "{answer}");
    assert!(stored_logo(&f.app, &code).await.unwrap().1.is_none());
}

#[tokio::test]
async fn a_snapshot_carries_a_hundred_images_at_most() {
    let f = fixture().await;
    let mark = logo(32, 10);
    let mut body = portfolio(json!({}), json!({}));
    let account = &mut body["snapshot"]["accounts"][0];
    account["balance"] = json!("101.00");
    account["holdings"] = (0..=100)
        .map(|i| {
            json!({"id": format!("deal-{i}"), "name": "Acme Robotics", "quantity": "1",
                "value": "1.00", "logo": mark})
        })
        .collect();
    let (status, answer) = push(&f.app, &f.key, &body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
    let errors = answer["errors"].as_object().unwrap();
    assert_eq!(errors.len(), 1, "{answer}");
    let refusal = &errors["snapshot.accounts[0].holdings[100].logo"];
    assert!(
        refusal.as_str().unwrap().contains("at most 100"),
        "{refusal}"
    );

    // Within the cap, the lines without a logo are welcome.
    body["snapshot"]["accounts"][0]["holdings"][100]
        .as_object_mut()
        .unwrap()
        .remove("logo");
    let (status, answer) = push(&f.app, &f.key, &body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["accounts"][0]["logos"]["stored"], 100, "{answer}");
}

#[tokio::test]
async fn a_logo_that_is_not_a_small_png_names_its_field() {
    let f = fixture().await;
    // What an image may be instead of a small PNG.
    let svg = STANDARD.encode(br#"<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"/>"#);
    let jpeg = STANDARD.encode([0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F']);
    let truncated = {
        // Pixels that do not compress to a few bytes, so half the file is half the image.
        let varied = image::RgbaImage::from_fn(64, 64, |x, y| {
            image::Rgba([(x * 7 + y * 13) as u8, (x * y) as u8, (x ^ y) as u8, 255])
        });
        let mut whole = Vec::new();
        image::DynamicImage::ImageRgba8(varied)
            .write_to(
                &mut std::io::Cursor::new(&mut whole),
                image::ImageFormat::Png,
            )
            .unwrap();
        STANDARD.encode(&whole[..whole.len() / 2])
    };
    let cases = vec![
        (json!({"logo": svg}), "logo", "PNG image"),
        (json!({"logo": jpeg}), "logo", "PNG image"),
        (json!({"logo": truncated}), "logo", "can be read"),
        (
            json!({"logo": "https://example.org/logo.png"}),
            "logo",
            "base64",
        ),
        (json!({"logo": logo(300, 10)}), "logo", "pixels a side"),
        (json!({"logo": logo(16, 10)}), "logo", "pixels a side"),
        (json!({"logo": "A".repeat(70_000)}), "logo", "at most 48 KB"),
        (
            json!({"logoDark": logo(64, 10)}),
            "logoDark",
            "only read with logo",
        ),
        (
            json!({"logoUrl": "https://example.org/logo.png"}),
            "logoUrl",
            "unknown field",
        ),
    ];
    assert_each_is_refused(&f, cases).await;
}
