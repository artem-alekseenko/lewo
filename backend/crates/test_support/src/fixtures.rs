//! Fixture loading from approved repository roots only.

use std::fs;
use std::path::{Component, Path, PathBuf};

use thiserror::Error;

/// Errors while resolving or reading fixtures.
#[derive(Debug, Error)]
pub enum FixtureError {
    #[error("repository root not found from {start}")]
    RepoRootNotFound { start: PathBuf },
    #[error("path traversal rejected for {requested}")]
    PathTraversal { requested: String },
    #[error("fixture root not approved: {root}")]
    UnapprovedRoot { root: String },
    #[error("read fixture {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("parse fixture {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

/// Loads fixtures from approved repository-relative roots.
#[derive(Debug, Clone)]
pub struct FixtureLoader {
    repo_root: PathBuf,
}

impl FixtureLoader {
    /// Discover the repository root by walking upward for the workspace layout.
    pub fn from_repo_root() -> Result<Self, FixtureError> {
        let start = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = find_repo_root(&start)?;
        Ok(Self { repo_root })
    }

    #[must_use]
    pub fn repo_root(&self) -> &Path {
        &self.repo_root
    }

    /// Read a UTF-8 fixture relative to an approved root.
    ///
    /// Approved roots:
    /// - `specs/001-language-profile-onboarding/contracts/fixtures`
    /// - `backend/dependency-probes/fixtures`
    /// - `backend/crates/lewo_tests/fixtures`
    pub fn read_text(&self, approved_root: &str, relative: &str) -> Result<String, FixtureError> {
        let path = self.resolve(approved_root, relative)?;
        fs::read_to_string(&path).map_err(|source| FixtureError::Read { path, source })
    }

    /// Read and parse a JSON fixture.
    pub fn read_json<T: serde::de::DeserializeOwned>(
        &self,
        approved_root: &str,
        relative: &str,
    ) -> Result<T, FixtureError> {
        let path = self.resolve(approved_root, relative)?;
        let text = fs::read_to_string(&path).map_err(|source| FixtureError::Read {
            path: path.clone(),
            source,
        })?;
        serde_json::from_str(&text).map_err(|source| FixtureError::Parse { path, source })
    }

    /// Resolve an approved fixture path without reading it.
    pub fn resolve(&self, approved_root: &str, relative: &str) -> Result<PathBuf, FixtureError> {
        validate_approved_root(approved_root)?;
        reject_traversal(relative)?;

        let root = self.repo_root.join(approved_root);
        let candidate = root.join(relative);
        // Defense in depth: resolved path must remain under the approved root prefix.
        let root_norm = normalize_path(&root);
        let cand_norm = normalize_path(&candidate);
        if !cand_norm.starts_with(&root_norm) {
            return Err(FixtureError::PathTraversal {
                requested: relative.to_owned(),
            });
        }
        Ok(candidate)
    }
}

const CONTRACT_FIXTURES: &str = "specs/001-language-profile-onboarding/contracts/fixtures";
const PROBE_FIXTURES: &str = "backend/dependency-probes/fixtures";
const LEWO_TEST_FIXTURES: &str = "backend/crates/lewo_tests/fixtures";

fn validate_approved_root(root: &str) -> Result<(), FixtureError> {
    if root == CONTRACT_FIXTURES || root == PROBE_FIXTURES || root == LEWO_TEST_FIXTURES {
        Ok(())
    } else {
        Err(FixtureError::UnapprovedRoot {
            root: root.to_owned(),
        })
    }
}

fn reject_traversal(relative: &str) -> Result<(), FixtureError> {
    let path = Path::new(relative);
    if path.is_absolute() {
        return Err(FixtureError::PathTraversal {
            requested: relative.to_owned(),
        });
    }
    for component in path.components() {
        if matches!(component, Component::ParentDir | Component::RootDir) {
            return Err(FixtureError::PathTraversal {
                requested: relative.to_owned(),
            });
        }
    }
    Ok(())
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                let _ = out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn find_repo_root(start: &Path) -> Result<PathBuf, FixtureError> {
    let mut current = start.to_path_buf();
    loop {
        if current.join("backend/Cargo.toml").is_file()
            && current
                .join("specs/001-language-profile-onboarding")
                .is_dir()
        {
            return Ok(current);
        }
        if !current.pop() {
            return Err(FixtureError::RepoRootNotFound {
                start: start.to_path_buf(),
            });
        }
    }
}

/// Approved contract fixture root (repository-relative).
#[must_use]
pub fn contract_fixtures_root() -> &'static str {
    CONTRACT_FIXTURES
}

/// Approved dependency-probe fixture root (repository-relative).
#[must_use]
pub fn probe_fixtures_root() -> &'static str {
    PROBE_FIXTURES
}

/// Approved integration-test fixture root (repository-relative).
#[must_use]
pub fn lewo_test_fixtures_root() -> &'static str {
    LEWO_TEST_FIXTURES
}
