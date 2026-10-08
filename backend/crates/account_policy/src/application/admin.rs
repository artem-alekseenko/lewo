//! Non-interactive grammar with bounded diagnostics, never echo untrusted arguments.
use super::PolicyError;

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
pub fn bounded_text(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= max && !value.chars().any(char::is_control)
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
            end: get("--ends-at", 64)?,
            reason: get("--reason", 512)?,
        },
        "status" => AdminCommand::Status {
            uid: get("--firebase-uid", 128)?,
        },
        "revoke" => AdminCommand::Revoke {
            uid: get("--firebase-uid", 128)?,
            reason: get("--reason", 512)?,
        },
        _ => {
            if values.contains_key("--ends-at") == values.contains_key("--indefinite") {
                return Err(bad());
            }
            AdminCommand::Grant {
                uid: get("--firebase-uid", 128)?,
                start: get("--starts-at", 64)?,
                end: if values.contains_key("--ends-at") {
                    Some(get("--ends-at", 64)?)
                } else {
                    None
                },
                reason: get("--reason", 512)?,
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
    #[test]
    fn duration_is_explicit_exclusive_and_errors_are_redacted() {
        for suffix in ["", "--ends-at 2027-01-01T00:00:00Z --indefinite"] {
            let error=parse(&arguments(&format!("grant --firebase-uid private-uid --starts-at 2026-01-01T00:00:00Z --reason test {suffix}"))).err().unwrap();
            assert!(!format!("{error:?} {error}").contains("private-uid"));
        }
        assert!(parse(&arguments("grant --firebase-uid private-uid --starts-at 2026-01-01T00:00:00Z --indefinite --reason test")).is_ok());
        assert!(parse(&arguments("status --firebase-uid uid --firebase-uid other")).is_err());
    }
}
