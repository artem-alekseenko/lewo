//! Module contribution only; account lifecycle/intake authorization belongs to its caller.
use super::PolicyError;
use async_trait::async_trait;
#[async_trait]
pub trait PolicyDataRights: Send + Sync {
    async fn export(&self, key: &str) -> Result<serde_json::Value, PolicyError>;
    async fn erase(&self, key: &str) -> Result<(), PolicyError>;
}
