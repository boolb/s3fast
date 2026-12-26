use std::collections::HashMap;
use std::sync::RwLock;

use aws_credential_types::Credentials;
use aws_sdk_s3::Client;
use aws_sdk_s3::config::{BehaviorVersion, Builder, Region};
use aws_sdk_s3::error::SdkError;

use crate::accounts::AccountConfig;

struct CachedClient {
    fingerprint: String,
    client: Client,
}

/// Maintains isolated `aws_sdk_s3::Client` instances per account & region, and
/// caches resolved bucket regions so cross-region AWS S3 buckets work seamlessly
/// without `301 PermanentRedirect` errors.
#[derive(Default)]
pub struct AccountPool {
    clients: RwLock<HashMap<(String, String), CachedClient>>,
    bucket_regions: RwLock<HashMap<(String, String), String>>,
}

impl AccountPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_client(&self, account: &AccountConfig) -> Client {
        let region = effective_region(account, None);
        self.get_client_in_region(account, &region)
    }

    pub fn get_client_in_region(&self, account: &AccountConfig, region: &str) -> Client {
        let region_key = effective_region(account, Some(region));
        let key = (account.id.clone(), region_key.clone());
        let fingerprint = format!("{}|{}", account.client_fingerprint(), region_key);

        if let Ok(guard) = self.clients.read()
            && let Some(cached) = guard.get(&key)
            && cached.fingerprint == fingerprint
        {
            return cached.client.clone();
        }

        let client = build_client_with_region(account, Some(&region_key));
        if let Ok(mut guard) = self.clients.write() {
            guard.insert(
                key,
                CachedClient {
                    fingerprint,
                    client: client.clone(),
                },
            );
        }
        client
    }

    pub fn remember_bucket_region(&self, account_id: &str, bucket: &str, region: &str) {
        let trimmed = region.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.bucket_regions.write() {
            guard.insert(
                (account_id.to_string(), bucket.to_string()),
                trimmed.to_string(),
            );
        }
    }

    pub async fn get_client_for_bucket(&self, account: &AccountConfig, bucket: &str) -> Client {
        if account
            .endpoint_url
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty())
        {
            return self.get_client(account);
        }

        let cache_key = (account.id.clone(), bucket.to_string());
        if let Ok(guard) = self.bucket_regions.read()
            && let Some(region) = guard.get(&cache_key)
        {
            return self.get_client_in_region(account, region);
        }

        let default_client = self.get_client(account);
        let detected_region = match default_client.head_bucket().bucket(bucket).send().await {
            Ok(resp) => resp.bucket_region().map(ToOwned::to_owned),
            Err(SdkError::ServiceError(ctx)) => ctx
                .raw()
                .headers()
                .get("x-amz-bucket-region")
                .map(ToOwned::to_owned),
            Err(_) => None,
        };

        let resolved = detected_region
            .filter(|r| !r.trim().is_empty())
            .unwrap_or_else(|| effective_region(account, None));

        self.remember_bucket_region(&account.id, bucket, &resolved);
        self.get_client_in_region(account, &resolved)
    }

    pub fn invalidate(&self, account_id: &str) {
        if let Ok(mut guard) = self.clients.write() {
            guard.retain(|(acc, _), _| acc != account_id);
        }
        if let Ok(mut guard) = self.bucket_regions.write() {
            guard.retain(|(acc, _), _| acc != account_id);
        }
    }
}

fn effective_region(account: &AccountConfig, region_override: Option<&str>) -> String {
    let raw = region_override.unwrap_or(&account.region).trim();
    if raw.is_empty() {
        "us-east-1".to_string()
    } else {
        raw.to_string()
    }
}

pub fn build_client(account: &AccountConfig) -> Client {
    build_client_with_region(account, None)
}

pub fn build_client_with_region(account: &AccountConfig, region_override: Option<&str>) -> Client {
    let creds = Credentials::new(
        account.access_key_id.clone(),
        account.secret_access_key.clone(),
        account.session_token.clone(),
        None,
        "s3fast",
    );

    let region = effective_region(account, region_override);

    let mut builder = Builder::new()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new(region))
        .credentials_provider(creds)
        .force_path_style(account.force_path_style);

    if let Some(endpoint) = account
        .endpoint_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        builder = builder.endpoint_url(endpoint);
    }

    Client::from_conf(builder.build())
}
