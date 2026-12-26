//! Same-origin static Vue asset service (T044).
//!
//! Serves an already-built distribution directory. Never builds Vue, never wires into
//! `main.rs`, and never falls back SPA navigation for `/api/**`, `/live`, or `/ready`.
//!
//! Containment is enforced after filesystem resolution (symlink-safe canonicalize).

use std::io;
use std::path::{Component, Path, PathBuf};

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use thiserror::Error;
use tokio::fs::{self, File};
use tokio_util::io::ReaderStream;

/// Errors constructing a static asset service.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum StaticAssetError {
    #[error("static asset root must not be empty")]
    EmptyRoot,
    #[error("static asset root is invalid")]
    InvalidRoot,
    #[error("static asset content security policy is invalid")]
    InvalidContentSecurityPolicy,
}

/// Injectable static asset service rooted at a built Vue `dist` directory.
#[derive(Debug, Clone)]
pub struct StaticAssetService {
    root: PathBuf,
    content_security_policy: HeaderValue,
}

impl StaticAssetService {
    /// Create a service for an absolute `root` whose delivered files carry
    /// `content_security_policy` as their `Content-Security-Policy` header.
    ///
    /// The directory need not exist until a request is served; request handling fails
    /// safely when the root cannot be canonicalized.
    pub fn new(
        root: impl Into<PathBuf>,
        content_security_policy: &str,
    ) -> Result<Self, StaticAssetError> {
        let root = root.into();
        if root.as_os_str().is_empty() {
            return Err(StaticAssetError::EmptyRoot);
        }
        if !root.is_absolute() {
            return Err(StaticAssetError::InvalidRoot);
        }
        if root.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(StaticAssetError::InvalidRoot);
        }
        // Reject filesystem roots (`/` or an isolated drive root). Existence is
        // checked safely at request time; a non-existent absolute dist path is fine.
        if is_filesystem_root_only(&root) {
            return Err(StaticAssetError::InvalidRoot);
        }
        if content_security_policy.trim().is_empty() {
            return Err(StaticAssetError::InvalidContentSecurityPolicy);
        }
        let content_security_policy = HeaderValue::from_str(content_security_policy)
            .map_err(|_| StaticAssetError::InvalidContentSecurityPolicy)?;
        Ok(Self {
            root,
            content_security_policy,
        })
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Router that serves GET/HEAD for static content and SPA navigation as fallback.
    pub fn into_router(self) -> Router {
        Router::new().fallback(get({
            let service = self;
            move |req: Request| {
                let service = service.clone();
                async move { service.handle_request(req).await }
            }
        }))
    }

    /// Handle a single static-asset or SPA navigation request.
    pub async fn handle_request(&self, req: Request) -> Response {
        match *req.method() {
            Method::GET | Method::HEAD => {}
            _ => {
                return (StatusCode::METHOD_NOT_ALLOWED, "method not allowed").into_response();
            }
        }

        let path = req.uri().path();
        if is_reserved_api_or_health_path(path) {
            return not_found();
        }

        let relative = match sanitize_relative_path(path) {
            Some(rel) => rel,
            None => return not_found(),
        };

        let canonical_root = match fs::canonicalize(&self.root).await {
            Ok(root) => root,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return not_found(),
            Err(_) => {
                return (StatusCode::INTERNAL_SERVER_ERROR, "static asset error").into_response();
            }
        };

        let serve_path = match resolve_contained_serve_path(&canonical_root, &self.root, &relative)
            .await
        {
            Ok(Some(path)) => path,
            Ok(None) => return not_found(),
            Err(_) => {
                return (StatusCode::INTERNAL_SERVER_ERROR, "static asset error").into_response();
            }
        };

        if !is_safe_deliverable_file(&canonical_root, &serve_path) {
            return not_found();
        }

        respond_file(
            req.method().clone(),
            &serve_path,
            self.content_security_policy.clone(),
        )
        .await
    }
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "not found").into_response()
}

fn is_reserved_api_or_health_path(path: &str) -> bool {
    let trimmed = path.trim_end_matches('/');
    trimmed == "/api" || trimmed.starts_with("/api/") || trimmed == "/live" || trimmed == "/ready"
}

fn sanitize_relative_path(request_path: &str) -> Option<PathBuf> {
    let stripped = request_path.trim_start_matches('/');
    if stripped.is_empty() {
        return Some(PathBuf::new());
    }
    let mut out = PathBuf::new();
    for component in Path::new(stripped).components() {
        match component {
            Component::Normal(part) => {
                let text = part.to_string_lossy();
                if text.starts_with('.') {
                    return None;
                }
                out.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

fn path_is_beneath_canonical_root(canonical_root: &Path, canonical_target: &Path) -> bool {
    canonical_target.starts_with(canonical_root)
}

async fn canonicalize_contained(
    canonical_root: &Path,
    candidate: &Path,
) -> io::Result<Option<PathBuf>> {
    match fs::canonicalize(candidate).await {
        Ok(canon) => {
            if path_is_beneath_canonical_root(canonical_root, &canon) {
                Ok(Some(canon))
            } else {
                Ok(None)
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

async fn resolve_contained_serve_path(
    canonical_root: &Path,
    configured_root: &Path,
    relative: &Path,
) -> io::Result<Option<PathBuf>> {
    let candidate = configured_root.join(relative);
    match fs::symlink_metadata(&candidate).await {
        Ok(meta) if meta.file_type().is_symlink() || meta.is_file() || meta.is_dir() => {
            if meta.is_dir()
                || (meta.file_type().is_symlink() && dir_via_symlink(&candidate).await?)
            {
                let index = candidate.join("index.html");
                return canonicalize_contained(canonical_root, &index).await;
            }
            canonicalize_contained(canonical_root, &candidate).await
        }
        Ok(_) => Ok(None),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            if should_spa_fallback(relative) {
                let index = configured_root.join("index.html");
                return canonicalize_contained(canonical_root, &index).await;
            }
            Ok(None)
        }
        Err(err) => Err(err),
    }
}

async fn dir_via_symlink(path: &Path) -> io::Result<bool> {
    match fs::metadata(path).await {
        Ok(meta) => Ok(meta.is_dir()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn should_spa_fallback(relative: &Path) -> bool {
    relative.extension().is_none()
}

/// True when `path` is absolute but has no normal path component (e.g. `/` or `C:\`).
fn is_filesystem_root_only(path: &Path) -> bool {
    !path.components().any(|c| matches!(c, Component::Normal(_)))
}

/// Allowlist of browser-deliverable compiled artifact extensions, plus a denylist for
/// known source/secret/deployment names that must never be served even if renamed oddly.
///
/// Dotfile policy is evaluated on the path relative to the canonical asset root so that
/// ancestors such as `/.local/` do not block a valid distribution.
fn is_safe_deliverable_file(canonical_root: &Path, canonical_target: &Path) -> bool {
    let Ok(relative) = canonical_target.strip_prefix(canonical_root) else {
        return false;
    };
    if path_has_dotfile_segment(relative) {
        return false;
    }
    let Some(name) = canonical_target.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let name_l = name.to_ascii_lowercase();
    if is_denied_basename(&name_l) {
        return false;
    }
    let Some(ext) = canonical_target.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext_l = ext.to_ascii_lowercase();
    if is_denied_extension(&ext_l) {
        return false;
    }
    is_allowed_extension(&ext_l)
}

fn path_has_dotfile_segment(path: &Path) -> bool {
    path.components().any(|c| match c {
        Component::Normal(part) => part.to_string_lossy().starts_with('.'),
        _ => false,
    })
}

fn is_denied_extension(ext: &str) -> bool {
    matches!(
        ext,
        "ts" | "tsx"
            | "vue"
            | "rs"
            | "scss"
            | "sass"
            | "less"
            | "map"
            | "pem"
            | "key"
            | "crt"
            | "p12"
            | "pfx"
            | "hmac"
    )
}

fn is_allowed_extension(ext: &str) -> bool {
    matches!(
        ext,
        "html"
            | "js"
            | "mjs"
            | "css"
            | "json"
            | "wasm"
            | "webmanifest"
            | "ico"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "svg"
            | "webp"
            | "avif"
            | "woff"
            | "woff2"
            | "ttf"
            | "txt"
            | "xml"
    )
}

fn is_denied_basename(name: &str) -> bool {
    if name == ".env" || name.starts_with(".env.") {
        return true;
    }
    matches!(
        name,
        "dockerfile"
            | "docker-compose.yml"
            | "docker-compose.yaml"
            | "cargo.toml"
            | "cargo.lock"
            | "package.json"
            | "package-lock.json"
            | "pnpm-lock.yaml"
            | "yarn.lock"
    ) || name.starts_with("vite.config.")
}

async fn respond_file(
    method: Method,
    path: &Path,
    content_security_policy: HeaderValue,
) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache = cache_control_for(path);

    let file = match File::open(path).await {
        Ok(file) => file,
        Err(_) => return not_found(),
    };
    let meta = match file.metadata().await {
        Ok(meta) => meta,
        Err(_) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, "static asset error").into_response();
        }
    };
    if !meta.is_file() {
        return not_found();
    }
    let len = meta.len();

    let builder = Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_str(mime.as_ref())
                .unwrap_or(HeaderValue::from_static("application/octet-stream")),
        )
        .header(header::CACHE_CONTROL, cache)
        .header(header::CONTENT_SECURITY_POLICY, content_security_policy)
        .header(header::CONTENT_LENGTH, len);

    if method == Method::HEAD {
        return builder.body(Body::empty()).unwrap_or_else(|_| {
            (StatusCode::INTERNAL_SERVER_ERROR, "static asset error").into_response()
        });
    }

    let stream = ReaderStream::new(file);
    builder.body(Body::from_stream(stream)).unwrap_or_else(|_| {
        (StatusCode::INTERNAL_SERVER_ERROR, "static asset error").into_response()
    })
}

fn cache_control_for(path: &Path) -> HeaderValue {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if name.eq_ignore_ascii_case("index.html") {
        return HeaderValue::from_static("no-cache");
    }
    if looks_hashed_immutable(name) {
        return HeaderValue::from_static("public, max-age=31536000, immutable");
    }
    HeaderValue::from_static("no-cache")
}

/// Deterministic hashed-asset heuristic (Vite-style `name-<hash>.ext`).
fn looks_hashed_immutable(file_name: &str) -> bool {
    let Some((stem, _ext)) = file_name.rsplit_once('.') else {
        return false;
    };
    let Some((_prefix, hash)) = stem.rsplit_once('-') else {
        return false;
    };
    let len = hash.len();
    (8..=64).contains(&len) && hash.chars().all(|c| c.is_ascii_hexdigit())
}
