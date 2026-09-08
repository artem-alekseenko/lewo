//! Re-export of the completion-projection persistence contract owned by
//! [`crate::application::deliver_profile_event`].

pub use crate::application::deliver_profile_event::{
    CompletionProjectionRepository, CompletionProjectionRepositoryError,
    FirstLanguageSetAcceptedV1, PersistCompletionProjectionOutcome,
};
