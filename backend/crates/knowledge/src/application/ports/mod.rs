//! Application ports for `knowledge`.
//!
//! Provider-neutral ports are defined here; infrastructure types never enter their
//! signatures.

pub mod quota;
pub mod source;
pub mod store;

pub use source::{
    KnowledgeSource, PrivacyClass, QuotaMargin, QuotaPeriod, QuotaPolicy, QuotaScope, QuotaUnit,
    SourceAnswer, SourceDeclaration, SourceError, SourceKind, SourceRequest, SourceSense,
    SourceTranslation, StoragePermission,
};
