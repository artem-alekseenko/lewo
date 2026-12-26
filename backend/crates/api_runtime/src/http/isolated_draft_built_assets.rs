//! Static serving of the draft pages emitted by the isolated Vite build.
//!
//! These tests use the existing static asset service. They do not add routes.
//! The success case builds with the isolated Vite pair and serves the pages
//! written by `web/isolated-draft-document-plugin.ts`. An extensionless file
//! at the same public path is not delivered as HTML.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::router::router_shell_with_static_assets;
use super::static_assets::StaticAssetService;

const DRAFT_MARKER: &str = "Non-production test draft, not an approved production legal text.";
const TERMS_VERSION: &str = "test-draft-terms-1";
const PRIVACY_VERSION: &str = "test-draft-privacy-1";
const TERMS_PAGE: &str = "legal/terms/index.html";
const PRIVACY_PAGE: &str = "legal/privacy/index.html";

struct TempDist {
    path: PathBuf,
}

impl TempDist {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "lewo-isolated-draft-{label}-{nanos}-{}",
            process::id()
        ));
        fs::create_dir_all(&path).expect("temp dist");
        Self { path }
    }
}

impl Drop for TempDist {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn repository_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("repository root")
}

fn media_type(content_type: &str) -> &str {
    content_type.split(';').next().unwrap_or("").trim()
}

fn run_isolated_draft_vite_build(out_dir: &Path) {
    let web = repository_root().join("web");
    let vite = web.join("node_modules/.bin/vite");
    let out_dir_arg = out_dir.display().to_string();
    let output = Command::new(&vite)
        .current_dir(&web)
        .args([
            "build",
            "--outDir",
            out_dir_arg.as_str(),
            "--emptyOutDir",
            "--logLevel",
            "error",
        ])
        .env("VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT", "lewo-test")
        .env("VITE_FIREBASE_PROJECT_ID", "lewo-test")
        .output()
        .unwrap_or_else(|error| {
            panic!(
                "isolated vite build failed to start at {}: {error}",
                vite.display()
            )
        });
    assert!(
        output.status.success(),
        "isolated vite build failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn read_built_page(dist: &Path, relative: &str) -> String {
    let path = dist.join(relative);
    assert!(
        path.is_file(),
        "isolated build did not emit {relative} under {}",
        dist.display()
    );
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {relative}: {error}"))
}

async fn static_response(root: &Path, method: &str, uri: &str) -> (StatusCode, String, String) {
    let service = StaticAssetService::new(root, "default-src 'self'").expect("absolute dist");
    let app = router_shell_with_static_assets(service);
    let response = app
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("static response");
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let body = String::from_utf8_lossy(&bytes).into_owned();
    (status, content_type, body)
}

#[tokio::test]
async fn isolated_draft_built_pages_are_served_as_text_html() {
    let dist = TempDist::new("pages");
    run_isolated_draft_vite_build(&dist.path);
    let terms = read_built_page(&dist.path, TERMS_PAGE);
    let privacy = read_built_page(&dist.path, PRIVACY_PAGE);

    assert!(terms.contains(DRAFT_MARKER));
    assert!(terms.contains(TERMS_VERSION));
    assert!(!terms.contains(PRIVACY_VERSION));
    assert!(privacy.contains(DRAFT_MARKER));
    assert!(privacy.contains(PRIVACY_VERSION));
    assert!(!privacy.contains(TERMS_VERSION));
    assert!(terms.contains("lang=\"en\""));
    assert!(privacy.contains("lang=\"en\""));

    for (uri, expected, version) in [
        ("/legal/terms", terms.as_str(), TERMS_VERSION),
        ("/legal/terms/index.html", terms.as_str(), TERMS_VERSION),
        ("/legal/privacy", privacy.as_str(), PRIVACY_VERSION),
        (
            "/legal/privacy/index.html",
            privacy.as_str(),
            PRIVACY_VERSION,
        ),
    ] {
        let (status, content_type, body) = static_response(&dist.path, "GET", uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert_eq!(
            media_type(&content_type),
            "text/html",
            "{uri} {content_type}"
        );
        assert_eq!(body, expected, "{uri}");
        assert!(body.contains(DRAFT_MARKER), "{uri}");
        assert!(body.contains(version), "{uri}");
    }

    let (status, content_type, body) = static_response(&dist.path, "HEAD", "/legal/terms").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(media_type(&content_type), "text/html", "{content_type}");
    assert!(body.is_empty());
}

#[tokio::test]
async fn isolated_draft_extensionless_file_is_not_html() {
    let dist = TempDist::new("extensionless");
    fs::write(dist.path.join("index.html"), b"<html>spa</html>").expect("spa index");
    fs::create_dir_all(dist.path.join("legal")).expect("legal dir");
    let payload = format!("<html lang=\"en\"><main>{DRAFT_MARKER}</main></html>");
    fs::write(dist.path.join("legal").join("terms"), payload.as_bytes()).expect("extensionless");

    let (status, content_type, body) = static_response(&dist.path, "GET", "/legal/terms").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_ne!(media_type(&content_type), "text/html");
    assert_eq!(body, "not found");
    assert!(!body.contains(DRAFT_MARKER));
    assert!(!body.contains("spa"));
}
