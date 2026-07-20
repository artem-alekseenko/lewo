//! Generic HTTP helpers for integration tests.

use anyhow::{Context, Result};
use reqwest::{Client, Method, RequestBuilder, Response, Url};
use serde::Serialize;

/// Thin wrapper around `reqwest::Client` with base-URL helpers.
#[derive(Clone, Debug)]
pub struct TestHttpClient {
    client: Client,
    base: Url,
}

impl TestHttpClient {
    /// Construct a client for `base` (must be an absolute URL).
    pub fn new(base: &str) -> Result<Self> {
        let base = Url::parse(base).context("parse HTTP base URL")?;
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context("build HTTP client")?;
        Ok(Self { client, base })
    }

    #[must_use]
    pub fn client(&self) -> &Client {
        &self.client
    }

    /// Begin a request against a path relative to the base URL.
    pub fn request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        let url = self
            .base
            .join(path.trim_start_matches('/'))
            .with_context(|| format!("join path `{path}` to base"))?;
        Ok(self.client.request(method, url))
    }

    pub async fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<(u16, T)> {
        let response = self.request(Method::GET, path)?.send().await?;
        decode_json(response).await
    }

    pub async fn post_json<B: Serialize, T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<(u16, T)> {
        let response = self.request(Method::POST, path)?.json(body).send().await?;
        decode_json(response).await
    }
}

async fn decode_json<T: serde::de::DeserializeOwned>(response: Response) -> Result<(u16, T)> {
    let status = response.status().as_u16();
    let value = response
        .json::<T>()
        .await
        .context("decode JSON response body")?;
    Ok((status, value))
}
