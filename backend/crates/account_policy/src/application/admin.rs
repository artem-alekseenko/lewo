//! Non-interactive grammar with bounded diagnostics, never echo untrusted arguments.
use super::PolicyError;
use std::fmt;

/// Canonical Firebase issuer for `lewo-prod` (FR-002, FR-009). CLI and digest share this value.
pub const CANONICAL_FIREBASE_ISSUER: &str = "https://securetoken.google.com/lewo-prod";

const MAX_UID_CHARS: usize = 128;
const MAX_INSTANT_CHARS: usize = 64;
const MAX_REASON_CHARS: usize = 512;
const MAX_OPERATOR_CHARS: usize = 128;

pub enum AdminCommand {
    BetaStatus,
    BetaEnd {
        end: String,
        reason: String,
    },
    Grant {
        uid: String,
        start: String,
        end: Option<String>,
        reason: String,
    },
    Revoke {
        uid: String,
        reason: String,
    },
    Status {
        uid: String,
    },
}

impl fmt::Debug for AdminCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BetaStatus => formatter.write_str("BetaStatus"),
            Self::BetaEnd { .. } => formatter
                .debug_struct("BetaEnd")
                .field("end", &"REDACTED")
                .field("reason", &"REDACTED")
                .finish(),
            Self::Grant { .. } => formatter
                .debug_struct("Grant")
                .field("uid", &"REDACTED")
                .field("start", &"REDACTED")
                .field("end", &"REDACTED")
                .field("reason", &"REDACTED")
                .finish(),
            Self::Revoke { .. } => formatter
                .debug_struct("Revoke")
                .field("uid", &"REDACTED")
                .field("reason", &"REDACTED")
                .finish(),
            Self::Status { .. } => formatter
                .debug_struct("Status")
                .field("uid", &"REDACTED")
                .finish(),
        }
    }
}

pub fn bounded_text(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= max && !value.chars().any(char::is_control)
}

/// Operator IDs are required attribution for every admin process, including reads (FR-009).
pub fn operator_is_bounded(operator: &str) -> bool {
    bounded_text(operator, MAX_OPERATOR_CHARS)
}

pub fn parse(args: &[String]) -> Result<AdminCommand, PolicyError> {
    let bad = || PolicyError::InvalidRequest;
    let mut values = std::collections::BTreeMap::new();
    let (command, offset) = match args.first().map(String::as_str) {
        Some("open-beta") => match args.get(1).map(String::as_str) {
            Some("status") => ("beta-status", 2),
            Some("set-end") => ("beta-end", 2),
            _ => return Err(bad()),
        },
        Some("grant") => ("grant", 1),
        Some("revoke") => ("revoke", 1),
        Some("status") => ("status", 1),
        _ => return Err(bad()),
    };
    let mut index = offset;
    while index < args.len() {
        let key = args[index].as_str();
        let value = if key == "--indefinite" {
            "".to_owned()
        } else {
            index += 1;
            args.get(index).ok_or_else(bad)?.clone()
        };
        if values.insert(key, value).is_some() {
            return Err(bad());
        }
        index += 1;
    }
    let allowed: &[&str] = match command {
        "beta-status" => &[],
        "beta-end" => &["--ends-at", "--reason"],
        "grant" => &[
            "--firebase-uid",
            "--starts-at",
            "--ends-at",
            "--indefinite",
            "--reason",
        ],
        "revoke" => &["--firebase-uid", "--reason"],
        _ => &["--firebase-uid"],
    };
    if values.keys().any(|k| !allowed.contains(k)) {
        return Err(bad());
    }
    let get = |name: &str, max| {
        values
            .get(name)
            .filter(|v| bounded_text(v, max))
            .cloned()
            .ok_or_else(bad)
    };
    Ok(match command {
        "beta-status" => AdminCommand::BetaStatus,
        "beta-end" => AdminCommand::BetaEnd {
            end: get("--ends-at", MAX_INSTANT_CHARS)?,
            reason: get("--reason", MAX_REASON_CHARS)?,
        },
        "status" => AdminCommand::Status {
            uid: get("--firebase-uid", MAX_UID_CHARS)?,
        },
        "revoke" => AdminCommand::Revoke {
            uid: get("--firebase-uid", MAX_UID_CHARS)?,
            reason: get("--reason", MAX_REASON_CHARS)?,
        },
        _ => {
            if values.contains_key("--ends-at") == values.contains_key("--indefinite") {
                return Err(bad());
            }
            AdminCommand::Grant {
                uid: get("--firebase-uid", MAX_UID_CHARS)?,
                start: get("--starts-at", MAX_INSTANT_CHARS)?,
                end: if values.contains_key("--ends-at") {
                    Some(get("--ends-at", MAX_INSTANT_CHARS)?)
                } else {
                    None
                },
                reason: get("--reason", MAX_REASON_CHARS)?,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn arguments(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }
    fn rendered(error: PolicyError) -> String {
        format!("{error:?} {error}")
    }
    fn assert_redacted_error(args: &str) {
        let error = parse(&arguments(args)).err().unwrap();
        let text = rendered(error);
        assert!(matches!(error, PolicyError::InvalidRequest));
        assert!(!text.contains("private-uid"));
        assert!(!text.contains("owner@example.test"));
        assert!(!text.contains("secret-token"));
    }
    #[test]
    fn duration_is_explicit_exclusive_and_errors_are_redacted() {
        for suffix in ["", "--ends-at 2027-01-01T00:00:00Z --indefinite"] {
            assert_redacted_error(&format!(
                "grant --firebase-uid private-uid --starts-at 2026-01-01T00:00:00Z --reason test {suffix}"
            ));
        }
        assert!(
            parse(&arguments(
                "grant --firebase-uid private-uid --starts-at 2026-01-01T00:00:00Z --indefinite --reason test"
            ))
            .is_ok()
        );
        assert!(parse(&arguments("status --firebase-uid uid --firebase-uid other")).is_err());
    }

    #[test]
    fn open_beta_status_and_set_end_match_quickstart_grammar() {
        assert!(matches!(
            parse(&arguments("open-beta status")).unwrap(),
            AdminCommand::BetaStatus
        ));
        let parsed = parse(&arguments(
            "open-beta set-end --ends-at 2026-12-30T21:00:00Z --reason initial-policy",
        ))
        .unwrap();
        match &parsed {
            AdminCommand::BetaEnd { end, reason } => {
                assert_eq!(end, "2026-12-30T21:00:00Z");
                assert_eq!(reason, "initial-policy");
            }
            _ => panic!("expected beta-end"),
        }
        assert!(parse(&arguments("open-beta")).is_err());
        assert!(
            parse(&arguments(
                "open-beta set-end --ends-at 2026-12-30T21:00:00Z"
            ))
            .is_err()
        );
        assert!(parse(&arguments("open-beta status --reason extra")).is_err());
    }

    #[test]
    fn grant_revoke_status_require_uid_and_mutation_reason() {
        let finite = parse(&arguments(
            "grant --firebase-uid private-uid --starts-at 2026-01-01T00:00:00Z --ends-at 2027-01-01T00:00:00Z --reason paid",
        ))
        .unwrap();
        match &finite {
            AdminCommand::Grant {
                uid,
                start,
                end,
                reason,
            } => {
                assert_eq!(uid, "private-uid");
                assert_eq!(start, "2026-01-01T00:00:00Z");
                assert_eq!(end.as_deref(), Some("2027-01-01T00:00:00Z"));
                assert_eq!(reason, "paid");
            }
            _ => panic!("expected grant"),
        }
        let indefinite = parse(&arguments(
            "grant --firebase-uid private-uid --starts-at 2026-01-01T00:00:00Z --indefinite --reason sponsor",
        ))
        .unwrap();
        match &indefinite {
            AdminCommand::Grant { end, .. } => assert!(end.is_none()),
            _ => panic!("expected indefinite grant"),
        }
        let revoke = parse(&arguments(
            "revoke --firebase-uid private-uid --reason end-of-trial",
        ))
        .unwrap();
        match &revoke {
            AdminCommand::Revoke { uid, reason } => {
                assert_eq!(uid, "private-uid");
                assert_eq!(reason, "end-of-trial");
            }
            _ => panic!("expected revoke"),
        }
        match parse(&arguments("status --firebase-uid private-uid")).unwrap() {
            AdminCommand::Status { uid } => assert_eq!(uid, "private-uid"),
            _ => panic!("expected status"),
        }
        assert_redacted_error("grant --firebase-uid private-uid --indefinite --reason test");
        assert_redacted_error(
            "grant --firebase-uid private-uid --starts-at 2026-01-01T00:00:00Z --indefinite",
        );
        assert_redacted_error("revoke --firebase-uid private-uid");
        assert_redacted_error("status");
        assert_redacted_error(
            "grant --firebase-uid private-uid --starts-at 2026-01-01T00:00:00Z --indefinite true --reason test",
        );
    }

    #[test]
    fn bounds_reject_empty_control_and_oversize_fields_without_echoing_uid() {
        assert_redacted_error(
            "grant --firebase-uid private-uid --starts-at 2026-01-01T00:00:00Z --indefinite --reason \u{0007}bad",
        );
        let oversize_reason = "r".repeat(MAX_REASON_CHARS + 1);
        let error = parse(&[
            "revoke".into(),
            "--firebase-uid".into(),
            "private-uid".into(),
            "--reason".into(),
            oversize_reason,
        ])
        .err()
        .unwrap();
        assert!(!rendered(error).contains("private-uid"));
        let oversize_uid = "u".repeat(MAX_UID_CHARS + 1);
        assert!(parse(&["status".into(), "--firebase-uid".into(), oversize_uid,]).is_err());
        assert!(!bounded_text("   ", 8));
        assert!(!operator_is_bounded(""));
        assert!(!operator_is_bounded(&"o".repeat(MAX_OPERATOR_CHARS + 1)));
        assert!(operator_is_bounded("owner-1"));
        assert_eq!(
            CANONICAL_FIREBASE_ISSUER,
            "https://securetoken.google.com/lewo-prod"
        );
    }

    fn assert_debug_hides_raw_arguments(command: &AdminCommand, secrets: &[&str]) {
        let text = format!("{command:?}");
        assert!(text.contains("REDACTED"));
        for secret in secrets {
            assert!(
                !text.contains(secret),
                "debug {text} leaked untrusted argument {secret}"
            );
        }
    }

    #[test]
    fn debug_redacts_uid_and_never_prints_email_or_token_material() {
        const EMAIL: &str = "owner@example.test";
        const TOKEN: &str = "secret-token";
        const KEY: &str = "sk-live-key-material";
        const PASSWORD: &str = "password-reset-token";
        let secrets = [EMAIL, TOKEN, KEY, PASSWORD, "private-uid"];
        let grant = parse(&[
            "grant".into(),
            "--firebase-uid".into(),
            EMAIL.into(),
            "--starts-at".into(),
            TOKEN.into(),
            "--ends-at".into(),
            KEY.into(),
            "--reason".into(),
            PASSWORD.into(),
        ])
        .unwrap();
        assert_debug_hides_raw_arguments(&grant, &secrets);
        let grant_indefinite = parse(&[
            "grant".into(),
            "--firebase-uid".into(),
            EMAIL.into(),
            "--starts-at".into(),
            TOKEN.into(),
            "--indefinite".into(),
            "--reason".into(),
            PASSWORD.into(),
        ])
        .unwrap();
        assert_debug_hides_raw_arguments(&grant_indefinite, &secrets);
        let beta_end = parse(&[
            "open-beta".into(),
            "set-end".into(),
            "--ends-at".into(),
            TOKEN.into(),
            "--reason".into(),
            EMAIL.into(),
        ])
        .unwrap();
        assert_debug_hides_raw_arguments(&beta_end, &secrets);
        let revoke = parse(&[
            "revoke".into(),
            "--firebase-uid".into(),
            EMAIL.into(),
            "--reason".into(),
            TOKEN.into(),
        ])
        .unwrap();
        assert_debug_hides_raw_arguments(&revoke, &secrets);
        let status = parse(&["status".into(), "--firebase-uid".into(), EMAIL.into()]).unwrap();
        assert_debug_hides_raw_arguments(&status, &secrets);
        for command in [
            parse(&arguments(
                "grant --firebase-uid private-uid --starts-at 2026-01-01T00:00:00Z --indefinite --reason test",
            ))
            .unwrap(),
            parse(&arguments(
                "revoke --firebase-uid private-uid --reason test",
            ))
            .unwrap(),
            parse(&arguments("status --firebase-uid private-uid")).unwrap(),
        ] {
            assert_debug_hides_raw_arguments(&command, &secrets);
        }
    }
}
