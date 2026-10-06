//! Non-production k6 policy-principal fixture entry point.

use std::path::PathBuf;

use api_runtime::k6_fixture::{FixtureAction, run_fixture};

fn usage() -> &'static str {
    "usage: provision_k6_identities <provision|cleanup> --input ABSOLUTE_MANIFEST_PATH"
}

fn parse_args() -> Result<(FixtureAction, PathBuf), &'static str> {
    let mut arguments = std::env::args().skip(1);
    let action = match arguments.next().as_deref() {
        Some("provision") => FixtureAction::Provision,
        Some("cleanup") => FixtureAction::Cleanup,
        _ => return Err(usage()),
    };
    if arguments.next().as_deref() != Some("--input") {
        return Err(usage());
    }
    let path = PathBuf::from(arguments.next().ok_or_else(usage)?);
    if !path.is_absolute() || arguments.next().is_some() {
        return Err(usage());
    }
    Ok((action, path))
}

#[tokio::main]
async fn main() {
    let result = async {
        let (action, manifest) = parse_args().map_err(String::from)?;
        run_fixture(action, &manifest)
            .await
            .map_err(|error| error.to_string())
    }
    .await;

    match result {
        Ok(summary) => println!("{summary}"),
        Err(message) => {
            eprintln!("provision_k6_identities: {message}");
            std::process::exit(1);
        }
    }
}
