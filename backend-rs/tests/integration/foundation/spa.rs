use picsou::testing::TestApp;
use reqwest::StatusCode;

fn site() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("picsou-spa-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(
        dir.join("index.html"),
        "<!doctype html><title>Picsou</title><div id=root></div>",
    )
    .unwrap();
    std::fs::write(dir.join("assets/index-abc123.js"), "console.log('picsou')").unwrap();
    std::fs::write(dir.join("favicon.svg"), "<svg/>").unwrap();
    std::fs::write(
        dir.join("manifest.webmanifest"),
        r#"{"name":"Picsou","short_name":"Picsou","start_url":"/","display":"standalone"}"#,
    )
    .unwrap();
    std::fs::write(dir.join("apple-touch-icon.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    std::fs::write(dir.with_extension("secret"), "nope").unwrap();
    dir
}

#[tokio::test]
async fn serves_the_web_manifest_and_touch_icon_with_expected_headers() {
    let dir = site();
    let app = TestApp::builder()
        .env("SPA_LOCATION", dir.display().to_string())
        .spawn()
        .await;
    let client = app.client();

    let manifest = client.get("/manifest.webmanifest").send().await;
    assert_eq!(manifest.status, StatusCode::OK);
    assert_eq!(
        manifest.header("content-type"),
        Some("application/manifest+json")
    );
    assert_eq!(manifest.header("cache-control"), Some("no-cache"));
    assert_eq!(manifest.header("x-content-type-options"), Some("nosniff"));
    assert!(
        manifest
            .header("content-security-policy")
            .unwrap()
            .contains("default-src 'self'"),
        "CSP must allow same-origin manifest"
    );
    assert_eq!(manifest.json()["short_name"], "Picsou");

    let icon = client.get("/apple-touch-icon.png").send().await;
    assert_eq!(icon.status, StatusCode::OK);
    assert_eq!(icon.header("content-type"), Some("image/png"));
    assert_eq!(icon.header("cache-control"), Some("no-cache"));

    let missing_manifest = client.get("/missing.webmanifest").send().await;
    assert_eq!(
        missing_manifest.status,
        StatusCode::NOT_FOUND,
        "a missing .webmanifest must 404 instead of falling back to index.html"
    );

    let _ = std::fs::remove_file(dir.with_extension("secret"));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn serves_the_app_with_index_fallback() {
    let dir = site();
    let app = TestApp::builder()
        .env("SPA_LOCATION", dir.display().to_string())
        .spawn()
        .await;
    let client = app.client();
    let root = client.get("/").send().await;
    assert_eq!(root.status, StatusCode::OK);
    assert!(root.text().contains("<title>Picsou</title>"));
    assert_eq!(root.header("cache-control"), Some("no-cache"));
    let etag = root.header("etag").unwrap().to_owned();
    assert!(etag.starts_with("W/\""));
    let route = client.get("/settings/security").send().await;
    assert_eq!(
        route.text(),
        root.text(),
        "client routes get index.html, even before setup"
    );
    let unchanged = client.get("/").header("if-none-match", &etag).send().await;
    assert_eq!(unchanged.status, StatusCode::NOT_MODIFIED);

    let asset = client.get("/assets/index-abc123.js").send().await;
    assert_eq!(asset.status, StatusCode::OK);
    assert_eq!(
        asset.header("cache-control"),
        Some("max-age=31536000, public, immutable")
    );
    let asset_tag = asset.header("etag").unwrap();
    let list = format!("\"stale\", {asset_tag}");
    for validator in [list.as_str(), "*"] {
        let hit = client
            .get("/assets/index-abc123.js")
            .header("if-none-match", validator)
            .send()
            .await;
        assert_eq!(hit.status, StatusCode::NOT_MODIFIED);
        assert!(hit.body.is_empty());
        for name in ["cache-control", "etag", "last-modified"] {
            assert_eq!(hit.header(name), asset.header(name));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("assets/index-abc123.js");
        let permissions = std::fs::metadata(&path).unwrap().permissions();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Privileged test runners may still be able to read a mode-000 file.
        if std::fs::File::open(&path).is_err() {
            let denied = client
                .get("/assets/index-abc123.js")
                .header("if-none-match", asset_tag)
                .send()
                .await;
            assert_eq!(denied.status, StatusCode::NOT_FOUND);
        }
        std::fs::set_permissions(path, permissions).unwrap();
    }
    std::fs::write(dir.join("assets/index-abc123.js"), "").unwrap();
    let miss = client
        .get("/assets/index-abc123.js")
        .header("if-none-match", asset_tag)
        .send()
        .await;
    assert_eq!(miss.status, StatusCode::OK);
    assert_ne!(miss.header("etag"), Some(asset_tag));
    assert!(miss.body.is_empty());
    assert_eq!(
        client
            .get("/assets/missing.js")
            .header("if-none-match", "*")
            .send()
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert!(asset.header("content-type").unwrap().contains("javascript"));
    assert_eq!(
        client.get("/assets/missing.js").send().await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client
            .get("/favicon.svg")
            .send()
            .await
            .header("cache-control"),
        Some("no-cache")
    );
    assert_eq!(
        client.get("/api/whatever").send().await.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "backend paths never fall back"
    );
    let name = dir
        .with_extension("secret")
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        !client
            .get(&format!("/%2e%2e/{name}"))
            .send()
            .await
            .text()
            .contains("nope")
    );
    assert!(
        !client
            .get(&format!("/..%2f{name}"))
            .send()
            .await
            .text()
            .contains("nope")
    );
    let _ = std::fs::remove_file(dir.with_extension("secret"));
    let _ = std::fs::remove_dir_all(dir);
}
