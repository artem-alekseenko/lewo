//! LanguageSet role-invariant suite for fixture family `profile/role-invariants` (T110).
//!
//! Drives the production `LanguageSet::try_accept` boundary with shared catalogue and
//! selection fixtures. Invalid combinations must return the exact FM-LS error and leave a
//! previously accepted set (the in-memory analogue of the profile head) unchanged
//! (DM-003..008, RISK-004).

use std::collections::BTreeSet;

use anyhow::{Context, Result, bail, ensure};
use language_profile::domain::catalogue::{
    CatalogueInput, LanguageOptionId, LanguageOptionInput, ValidatedCatalogue,
};
use language_profile::domain::language_set::{
    LanguageSet, LanguageSetError, LanguageSetRole, LanguageSetVersion, MAX_TARGET_LANGUAGES,
};
use serde::Deserialize;
use test_support::{FixtureLoader, lewo_test_fixtures_root};

const FAMILY: &str = "profile/role-invariants";
const FAMILY_DIR: &str = "profile/role-invariants";
const REQUIRED_CASE_IDS: &[&str] = &[
    "empty-targets",
    "duplicate-targets",
    "over-limit-targets",
    "native-as-target",
    "unsupported-native",
    "unsupported-learning",
    "unsupported-target",
    "script-required",
    "rtl",
    "region-variants",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FamilyManifest {
    fixture_family: String,
    catalogue: String,
    cases: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogueFixture {
    schema_version: u32,
    catalogue_version: u64,
    options: Vec<LanguageOptionFixture>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LanguageOptionFixture {
    language_option_id: String,
    language_subtag: String,
    script_subtag: Option<String>,
    region_subtag: Option<String>,
    bcp47_tag: String,
    direction: String,
    native_supported: bool,
    learning_supported: bool,
    target_supported: bool,
    requires_script_selection: bool,
    localized_name_key: String,
    autonym_nfc: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoleSelection {
    native_option_id: String,
    learning_option_id: String,
    target_option_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaseFixture {
    fixture_id: String,
    #[serde(default)]
    head: Option<RoleSelection>,
    attempt: RoleSelection,
    expected: ExpectedOutcome,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
enum ExpectedOutcome {
    #[serde(rename_all = "camelCase")]
    Accept {
        version: u64,
        native_option_id: String,
        learning_option_id: String,
        target_option_ids: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    Reject {
        error: String,
        #[serde(default)]
        role: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HeadSnapshot {
    version: u64,
    catalogue_version: u64,
    normalization_rule_version: String,
    native: String,
    learning: String,
    targets: Vec<String>,
}

struct Family {
    catalogue: ValidatedCatalogue,
    cases: Vec<CaseFixture>,
}

impl Family {
    fn load() -> Result<Self> {
        let loader = FixtureLoader::from_repo_root()?;
        let root = lewo_test_fixtures_root();
        let manifest: FamilyManifest = loader
            .read_json(root, &format!("{FAMILY_DIR}/manifest.json"))
            .context("read role-invariants manifest")?;
        ensure!(
            manifest.fixture_family == FAMILY,
            "fixture family must be {FAMILY}, got {}",
            manifest.fixture_family
        );

        let catalogue_fixture: CatalogueFixture = loader
            .read_json(root, &format!("{FAMILY_DIR}/{}", manifest.catalogue))
            .context("read role-invariants catalogue")?;
        let cases: Vec<CaseFixture> = loader
            .read_json(root, &format!("{FAMILY_DIR}/{}", manifest.cases))
            .context("read role-invariants cases")?;

        let input = CatalogueInput {
            schema_version: catalogue_fixture.schema_version,
            catalogue_version: catalogue_fixture.catalogue_version,
            content_digest: String::new(),
            options: catalogue_fixture
                .options
                .into_iter()
                .map(|option| LanguageOptionInput {
                    language_option_id: option.language_option_id,
                    language_subtag: option.language_subtag,
                    script_subtag: option.script_subtag,
                    region_subtag: option.region_subtag,
                    bcp47_tag: option.bcp47_tag,
                    direction: option.direction,
                    native_supported: option.native_supported,
                    learning_supported: option.learning_supported,
                    target_supported: option.target_supported,
                    requires_script_selection: option.requires_script_selection,
                    localized_name_key: option.localized_name_key,
                    autonym_nfc: option.autonym_nfc,
                })
                .collect(),
        }
        .with_recomputed_digest()
        .context("recompute catalogue digest")?;
        let catalogue =
            ValidatedCatalogue::try_from_input(input).context("validate catalogue fixture")?;

        Ok(Self { catalogue, cases })
    }

    fn case(&self, fixture_id: &str) -> Result<&CaseFixture> {
        self.cases
            .iter()
            .find(|case| case.fixture_id == fixture_id)
            .with_context(|| format!("missing fixture {fixture_id}"))
    }
}

fn parse_id(value: &str) -> Result<LanguageOptionId> {
    LanguageOptionId::parse(value).with_context(|| format!("parse option id {value}"))
}

fn parse_ids(values: &[String]) -> Result<Vec<LanguageOptionId>> {
    values.iter().map(|value| parse_id(value)).collect()
}

fn snapshot(set: &LanguageSet) -> HeadSnapshot {
    HeadSnapshot {
        version: set.version().get(),
        catalogue_version: set.catalogue_version().get(),
        normalization_rule_version: set.normalization_rule_version().to_owned(),
        native: set.native_option_id().canonical(),
        learning: set.learning_option_id().canonical(),
        targets: set
            .target_option_ids()
            .iter()
            .map(LanguageOptionId::canonical)
            .collect(),
    }
}

fn accept(
    catalogue: &ValidatedCatalogue,
    version: LanguageSetVersion,
    selection: &RoleSelection,
) -> Result<LanguageSet, LanguageSetError> {
    LanguageSet::try_accept(
        version,
        catalogue,
        parse_id(&selection.native_option_id).expect("native id"),
        parse_id(&selection.learning_option_id).expect("learning id"),
        parse_ids(&selection.target_option_ids).expect("target ids"),
    )
}

fn expected_error(code: &str, role: Option<&str>) -> Result<LanguageSetError> {
    let parsed_role = match role {
        Some("native") => Some(LanguageSetRole::Native),
        Some("learning") => Some(LanguageSetRole::Learning),
        Some("target") => Some(LanguageSetRole::Target),
        Some(other) => bail!("unknown role {other}"),
        None => None,
    };
    Ok(match code {
        "target_language_required" => LanguageSetError::TargetLanguageRequired,
        "duplicate_target_language" => LanguageSetError::DuplicateTargetLanguage,
        "target_language_limit_exceeded" => LanguageSetError::TargetLanguageLimitExceeded,
        "native_language_is_target" => LanguageSetError::NativeLanguageIsTarget,
        "unsupported_language" => LanguageSetError::UnsupportedLanguage {
            role: parsed_role.context("unsupported_language requires role")?,
        },
        "writing_system_required" => LanguageSetError::WritingSystemRequired {
            role: parsed_role.context("writing_system_required requires role")?,
        },
        other => bail!("unknown expected error {other}"),
    })
}

fn assert_case(family: &Family, fixture_id: &str) -> Result<()> {
    let case = family.case(fixture_id)?;
    let head = case
        .head
        .as_ref()
        .map(|selection| {
            accept(&family.catalogue, LanguageSetVersion::FIRST, selection)
                .with_context(|| format!("{fixture_id}: head must be a valid LanguageSet"))
        })
        .transpose()?;
    let head_before = head.as_ref().map(snapshot);

    let attempt = accept(&family.catalogue, LanguageSetVersion::FIRST, &case.attempt);

    match &case.expected {
        ExpectedOutcome::Accept {
            version,
            native_option_id,
            learning_option_id,
            target_option_ids,
        } => {
            let set = attempt.with_context(|| format!("{fixture_id}: expected accept"))?;
            ensure!(
                set.version().get() == *version,
                "{fixture_id}: version {} != {version}",
                set.version().get()
            );
            ensure!(
                set.native_option_id() == parse_id(native_option_id)?,
                "{fixture_id}: native option mismatch"
            );
            ensure!(
                set.learning_option_id() == parse_id(learning_option_id)?,
                "{fixture_id}: learning option mismatch"
            );
            let expected_targets = parse_ids(target_option_ids)?;
            ensure!(
                set.target_option_ids() == expected_targets.as_slice(),
                "{fixture_id}: target option mismatch"
            );
            let mut sorted = expected_targets.clone();
            sorted.sort_unstable();
            ensure!(
                expected_targets == sorted,
                "{fixture_id}: fixture expected targets must already be canonical-sorted"
            );
            ensure!(
                !set.target_option_ids().is_empty()
                    && set.target_option_ids().len() <= MAX_TARGET_LANGUAGES,
                "{fixture_id}: accepted target cardinality out of 1..=5"
            );
            let unique: BTreeSet<_> = set.target_option_ids().iter().copied().collect();
            ensure!(
                unique.len() == set.target_option_ids().len(),
                "{fixture_id}: accepted targets must be unique"
            );
            ensure!(
                !set.target_option_ids().contains(&set.native_option_id()),
                "{fixture_id}: native must not occur among targets"
            );
        }
        ExpectedOutcome::Reject { error, role } => {
            let actual = attempt.expect_err(&format!("{fixture_id}: expected reject"));
            let expected = expected_error(error, role.as_deref())?;
            ensure!(
                actual == expected,
                "{fixture_id}: {actual:?} != {expected:?}"
            );
            let Some(head) = head.as_ref() else {
                bail!("{fixture_id}: reject fixtures must declare a prior head");
            };
            ensure!(
                snapshot(head) == head_before.expect("head snapshot"),
                "{fixture_id}: rejected attempt must preserve the prior head"
            );
        }
    }
    Ok(())
}

#[test]
fn profile_domain_role_invariants_family_manifest_lists_required_cases() -> Result<()> {
    let family = Family::load()?;
    let ids: BTreeSet<&str> = family
        .cases
        .iter()
        .map(|case| case.fixture_id.as_str())
        .collect();
    ensure!(
        ids.len() == family.cases.len(),
        "role-invariants fixture ids must be unique"
    );
    for required in REQUIRED_CASE_IDS {
        ensure!(
            ids.contains(required),
            "required fixture {required} missing from {FAMILY}"
        );
    }
    Ok(())
}

#[test]
fn profile_domain_every_fixture_returns_exact_result_and_preserves_head() -> Result<()> {
    let family = Family::load()?;
    for case in &family.cases {
        assert_case(&family, &case.fixture_id)?;
    }
    Ok(())
}

#[test]
fn profile_domain_rejects_empty_targets_and_preserves_head() -> Result<()> {
    assert_case(&Family::load()?, "empty-targets")
}

#[test]
fn profile_domain_rejects_duplicate_targets_and_preserves_head() -> Result<()> {
    assert_case(&Family::load()?, "duplicate-targets")
}

#[test]
fn profile_domain_rejects_more_than_five_targets_and_preserves_head() -> Result<()> {
    assert_case(&Family::load()?, "over-limit-targets")
}

#[test]
fn profile_domain_rejects_native_as_target_and_preserves_head() -> Result<()> {
    assert_case(&Family::load()?, "native-as-target")
}

#[test]
fn profile_domain_rejects_unsupported_native_and_preserves_head() -> Result<()> {
    assert_case(&Family::load()?, "unsupported-native")
}

#[test]
fn profile_domain_rejects_unsupported_learning_and_preserves_head() -> Result<()> {
    assert_case(&Family::load()?, "unsupported-learning")
}

#[test]
fn profile_domain_rejects_unsupported_target_and_preserves_head() -> Result<()> {
    assert_case(&Family::load()?, "unsupported-target")
}

#[test]
fn profile_domain_rejects_unknown_option_and_preserves_head() -> Result<()> {
    assert_case(&Family::load()?, "unknown-option")
}

#[test]
fn profile_domain_rejects_script_required_and_preserves_head() -> Result<()> {
    assert_case(&Family::load()?, "script-required")
}

#[test]
fn profile_domain_accepts_rtl_roles_with_exact_option_ids() -> Result<()> {
    let family = Family::load()?;
    assert_case(&family, "rtl")?;
    let case = family.case("rtl")?;
    let set =
        accept(&family.catalogue, LanguageSetVersion::FIRST, &case.attempt).expect("rtl accept");
    let learning = family
        .catalogue
        .options()
        .iter()
        .find(|option| option.language_option_id() == set.learning_option_id())
        .context("learning option")?;
    let target = family
        .catalogue
        .options()
        .iter()
        .find(|option| option.language_option_id() == set.target_option_ids()[0])
        .context("target option")?;
    ensure!(learning.direction().as_str() == "rtl");
    ensure!(target.direction().as_str() == "rtl");
    Ok(())
}

#[test]
fn profile_domain_accepts_distinct_region_variants() -> Result<()> {
    assert_case(&Family::load()?, "region-variants")
}

#[test]
fn profile_domain_accepts_distinct_script_variants() -> Result<()> {
    assert_case(&Family::load()?, "script-variants")
}

#[test]
fn profile_domain_accepts_one_target() -> Result<()> {
    assert_case(&Family::load()?, "valid-one-target")
}

#[test]
fn profile_domain_accepts_five_targets() -> Result<()> {
    assert_case(&Family::load()?, "valid-five-targets")
}

#[test]
fn profile_domain_accepts_learning_among_targets() -> Result<()> {
    assert_case(&Family::load()?, "learning-among-targets")
}

#[test]
fn profile_domain_accepts_native_equal_learning() -> Result<()> {
    assert_case(&Family::load()?, "native-equals-learning")
}

#[test]
fn profile_domain_version_starts_at_one_and_increments_by_one() -> Result<()> {
    ensure!(LanguageSetVersion::FIRST.get() == 1);
    ensure!(LanguageSetVersion::new(0) == Err(LanguageSetError::InvalidZeroVersion));
    ensure!(LanguageSetVersion::FIRST.next()?.get() == 2);
    let family = Family::load()?;
    let first = family.case("valid-one-target")?;
    let v1 = accept(&family.catalogue, LanguageSetVersion::FIRST, &first.attempt)?;
    let v2 = accept(&family.catalogue, v1.version().next()?, &first.attempt)?;
    ensure!(v1.version().get() == 1);
    ensure!(v2.version().get() == 2);
    ensure!(v1.selection_eq(&v2));
    ensure!(
        snapshot(&v1).version == 1,
        "later version must not rewrite v1"
    );
    Ok(())
}

#[test]
fn profile_domain_one_accepted_set_holds_a_single_native_learning_and_target_set() -> Result<()> {
    let family = Family::load()?;
    let set = accept(
        &family.catalogue,
        LanguageSetVersion::FIRST,
        &family.case("valid-one-target")?.attempt,
    )?;
    ensure!(set.version().get() == 1);
    ensure!(set.target_option_ids().len() == 1);
    ensure!(set.native_option_id() != set.target_option_ids()[0]);
    Ok(())
}

#[test]
fn profile_domain_stored_selection_unchanged_when_catalogue_support_changes() -> Result<()> {
    let family = Family::load()?;
    let set = accept(
        &family.catalogue,
        LanguageSetVersion::FIRST,
        &family.case("valid-one-target")?.attempt,
    )?;
    let before = snapshot(&set);

    let mut evolved = CatalogueInput {
        schema_version: 1,
        catalogue_version: 2,
        content_digest: String::new(),
        options: family
            .catalogue
            .options()
            .iter()
            .map(|option| LanguageOptionInput {
                language_option_id: option.language_option_id().canonical(),
                language_subtag: option.language_subtag().as_str().to_owned(),
                script_subtag: option.script_subtag().map(|tag| tag.as_str().to_owned()),
                region_subtag: option.region_subtag().map(|tag| tag.as_str().to_owned()),
                bcp47_tag: option.bcp47_tag().as_str().to_owned(),
                direction: option.direction().as_str().to_owned(),
                native_supported: option.role_support().native(),
                learning_supported: option.role_support().learning(),
                target_supported: option.role_support().target(),
                requires_script_selection: option.requires_script_selection(),
                localized_name_key: option.localized_name_key().to_owned(),
                autonym_nfc: option.autonym_nfc().to_owned(),
            })
            .collect(),
    };
    let stored_target = set.target_option_ids()[0].canonical();
    let flipped = evolved
        .options
        .iter_mut()
        .find(|option| option.language_option_id == stored_target)
        .context("stored target option")?;
    flipped.target_supported = false;
    let evolved = evolved.with_recomputed_digest()?;
    let evolved = ValidatedCatalogue::try_from_input(evolved)?;
    ensure!(
        !evolved
            .options()
            .iter()
            .find(|option| option.language_option_id() == set.target_option_ids()[0])
            .context("evolved target")?
            .role_support()
            .target()
    );

    ensure!(snapshot(&set) == before);
    ensure!(set.catalogue_version().get() == 1);
    ensure!(evolved.catalogue_version().get() == 2);
    Ok(())
}
