use std::collections::BTreeMap;
use std::time::Duration;

use aws_sdk_s3::Client;
use aws_sdk_s3::error::{DisplayErrorContext, ProvideErrorMetadata, SdkError};
use aws_sdk_s3::presigning::PresigningConfig;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{
    BucketLocationConstraint, CreateBucketConfiguration, Delete, ObjectIdentifier,
};
use chrono::{DateTime, Utc};

use crate::error::{Result, S3FastError};

#[derive(Debug, Clone)]
pub struct ObjectProperties {
    pub content_type: Option<String>,
    pub content_length: u64,
    pub etag: Option<String>,
    pub last_modified: Option<DateTime<Utc>>,
    pub storage_class: Option<String>,
    pub cache_control: Option<String>,
    pub content_encoding: Option<String>,
    pub version_id: Option<String>,
    pub metadata: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct BucketInfo {
    pub name: String,
    pub created_at: Option<DateTime<Utc>>,
    pub region: Option<String>,
}

pub fn format_sdk_error<E>(err: &SdkError<E>) -> String
where
    E: ProvideErrorMetadata + std::fmt::Display + std::error::Error + 'static,
{
    match err {
        SdkError::ServiceError(ctx) => {
            let meta = ctx.err().meta();
            let status = ctx.raw().status().as_u16();
            match (meta.code(), meta.message()) {
                (Some(code), Some(msg)) => format!("{code}: {msg}"),
                (Some(code), None) => format!("{code} (HTTP {status})"),
                (None, Some(msg)) => format!("HTTP {status}: {msg}"),
                (None, None) => format!("S3 service error (HTTP {status})"),
            }
        }
        other => format!("{}", DisplayErrorContext(other)),
    }
}

#[derive(Debug, Clone)]
pub struct S3Entry {
    pub key: String,
    pub display_name: String,
    pub is_folder: bool,
    pub size: u64,
    pub last_modified: Option<DateTime<Utc>>,
    pub storage_class: Option<String>,
    pub etag: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ListPage {
    pub entries: Vec<S3Entry>,
    pub next_continuation_token: Option<String>,
    pub is_truncated: bool,
}

fn smithy_dt_to_utc(dt: &aws_sdk_s3::primitives::DateTime) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(dt.secs(), dt.subsec_nanos())
}

pub async fn list_buckets(client: &Client) -> Result<Vec<BucketInfo>> {
    let resp = client
        .list_buckets()
        .send()
        .await
        .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;

    let mut buckets: Vec<BucketInfo> = resp
        .buckets()
        .iter()
        .filter_map(|b| {
            let name = b.name()?.to_string();
            let created_at = b.creation_date().and_then(smithy_dt_to_utc);
            let region = b.bucket_region().map(ToOwned::to_owned);
            Some(BucketInfo {
                name,
                created_at,
                region,
            })
        })
        .collect();

    buckets.sort_by_key(|a| a.name.to_lowercase());
    Ok(buckets)
}

pub async fn list_objects_page(
    client: &Client,
    bucket: &str,
    prefix: &str,
    continuation_token: Option<&str>,
    max_keys: i32,
) -> Result<ListPage> {
    let mut req = client
        .list_objects_v2()
        .bucket(bucket)
        .delimiter("/")
        .max_keys(max_keys);

    if !prefix.is_empty() {
        req = req.prefix(prefix);
    }
    if let Some(token) = continuation_token {
        req = req.continuation_token(token);
    }

    let resp = req
        .send()
        .await
        .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;

    let mut folders = Vec::new();
    for cp in resp.common_prefixes() {
        if let Some(full_prefix) = cp.prefix() {
            let trimmed = full_prefix.strip_prefix(prefix).unwrap_or(full_prefix);
            let display_name = trimmed.trim_end_matches('/').to_string();
            if display_name.is_empty() {
                continue;
            }
            folders.push(S3Entry {
                key: full_prefix.to_string(),
                display_name,
                is_folder: true,
                size: 0,
                last_modified: None,
                storage_class: None,
                etag: None,
            });
        }
    }
    folders.sort_by_key(|a| a.display_name.to_lowercase());

    let mut files = Vec::new();
    for obj in resp.contents() {
        let Some(key) = obj.key() else {
            continue;
        };
        if key == prefix {
            continue;
        }
        let display_name = key.strip_prefix(prefix).unwrap_or(key).to_string();
        if display_name.is_empty() || display_name.ends_with('/') {
            continue;
        }
        files.push(S3Entry {
            key: key.to_string(),
            display_name,
            is_folder: false,
            size: obj.size().unwrap_or(0).max(0) as u64,
            last_modified: obj.last_modified().and_then(smithy_dt_to_utc),
            storage_class: obj.storage_class().map(|s| s.as_str().to_string()),
            etag: obj.e_tag().map(ToOwned::to_owned),
        });
    }
    files.sort_by_key(|a| a.display_name.to_lowercase());

    folders.extend(files);

    Ok(ListPage {
        entries: folders,
        next_continuation_token: resp.next_continuation_token().map(ToOwned::to_owned),
        is_truncated: resp.is_truncated().unwrap_or(false),
    })
}

pub async fn list_all_objects_recursive(
    client: &Client,
    bucket: &str,
    prefix: &str,
    include_folder_markers: bool,
) -> Result<Vec<S3Entry>> {
    let mut all = Vec::new();
    let mut token: Option<String> = None;

    loop {
        let mut req = client.list_objects_v2().bucket(bucket).max_keys(1000);
        if !prefix.is_empty() {
            req = req.prefix(prefix);
        }
        if let Some(t) = token.as_deref() {
            req = req.continuation_token(t);
        }

        let resp = req
            .send()
            .await
            .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;

        for obj in resp.contents() {
            let Some(key) = obj.key() else {
                continue;
            };
            let size = obj.size().unwrap_or(0).max(0) as u64;
            let is_marker = key.ends_with('/') && size == 0;
            if is_marker && !include_folder_markers {
                continue;
            }
            all.push(S3Entry {
                key: key.to_string(),
                display_name: key.strip_prefix(prefix).unwrap_or(key).to_string(),
                is_folder: is_marker,
                size,
                last_modified: obj.last_modified().and_then(smithy_dt_to_utc),
                storage_class: obj.storage_class().map(|s| s.as_str().to_string()),
                etag: obj.e_tag().map(ToOwned::to_owned),
            });
        }

        if resp.is_truncated().unwrap_or(false) {
            token = resp.next_continuation_token().map(ToOwned::to_owned);
            if token.is_none() {
                break;
            }
        } else {
            break;
        }
    }

    Ok(all)
}

pub async fn create_folder(client: &Client, bucket: &str, folder_prefix: &str) -> Result<()> {
    let normalized = if folder_prefix.ends_with('/') {
        folder_prefix.to_string()
    } else {
        format!("{folder_prefix}/")
    };

    client
        .put_object()
        .bucket(bucket)
        .key(normalized)
        .body(ByteStream::from_static(&[]))
        .send()
        .await
        .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;

    Ok(())
}

pub async fn delete_keys(client: &Client, bucket: &str, keys: &[String]) -> Result<usize> {
    if keys.is_empty() {
        return Ok(0);
    }

    let mut deleted = 0;
    for chunk in keys.chunks(1000) {
        let mut objects = Vec::with_capacity(chunk.len());
        for key in chunk {
            let ident = ObjectIdentifier::builder()
                .key(key)
                .build()
                .map_err(|err| S3FastError::S3(format!("Invalid object key: {err}")))?;
            objects.push(ident);
        }

        let delete = Delete::builder()
            .set_objects(Some(objects))
            .quiet(true)
            .build()
            .map_err(|err| S3FastError::S3(format!("Failed to build delete request: {err}")))?;

        let resp = client
            .delete_objects()
            .bucket(bucket)
            .delete(delete)
            .send()
            .await
            .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;

        if !resp.errors().is_empty() {
            let msg = resp
                .errors()
                .iter()
                .filter_map(|e| e.message().or(e.code()))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(S3FastError::S3(format!("Batch delete error: {msg}")));
        }

        deleted += chunk.len();
    }

    Ok(deleted)
}

pub async fn delete_prefix_recursive(client: &Client, bucket: &str, prefix: &str) -> Result<usize> {
    let entries = list_all_objects_recursive(client, bucket, prefix, true).await?;
    let mut keys: Vec<String> = entries.into_iter().map(|e| e.key).collect();
    if prefix.ends_with('/') && !keys.iter().any(|k| k == prefix) {
        keys.push(prefix.to_string());
    }
    delete_keys(client, bucket, &keys).await
}

pub async fn presigned_get_url(
    client: &Client,
    bucket: &str,
    key: &str,
    expires_in: Duration,
) -> Result<String> {
    let config = PresigningConfig::expires_in(expires_in)
        .map_err(|err| S3FastError::S3(format!("Invalid presign duration: {err}")))?;

    let presigned = client
        .get_object()
        .bucket(bucket)
        .key(key)
        .presigned(config)
        .await
        .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;

    Ok(presigned.uri().to_string())
}

/// Tests connectivity and credentials by listing buckets, returning the bucket count.
pub async fn test_connection(client: &Client) -> Result<usize> {
    let buckets = list_buckets(client).await?;
    Ok(buckets.len())
}

/// Creates a new S3 bucket, omitting `CreateBucketConfiguration` for `us-east-1` per S3 rules.
pub async fn create_bucket(client: &Client, bucket: &str, region: &str) -> Result<()> {
    let bucket = bucket.trim();
    if bucket.is_empty() {
        return Err(S3FastError::S3("Bucket name cannot be empty".into()));
    }

    let mut req = client.create_bucket().bucket(bucket);
    let region_trimmed = region.trim();
    if !region_trimmed.is_empty()
        && !region_trimmed.eq_ignore_ascii_case("us-east-1")
        && !region_trimmed.eq_ignore_ascii_case("auto")
    {
        let constraint = BucketLocationConstraint::from(region_trimmed);
        let cfg = CreateBucketConfiguration::builder()
            .location_constraint(constraint)
            .build();
        req = req.create_bucket_configuration(cfg);
    }

    req.send()
        .await
        .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;

    Ok(())
}

/// Deletes an empty S3 bucket.
pub async fn delete_bucket(client: &Client, bucket: &str) -> Result<()> {
    client
        .delete_bucket()
        .bucket(bucket)
        .send()
        .await
        .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;
    Ok(())
}

/// Percent-encodes an S3 `CopySource` (`bucket/key`) while preserving `/` path separators.
pub fn encode_copy_source(bucket: &str, key: &str) -> String {
    let mut out = String::with_capacity(bucket.len() + key.len() + 1);
    for (idx, part) in [bucket, key].into_iter().enumerate() {
        if idx == 1 {
            out.push('/');
        }
        for b in part.as_bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                    out.push(*b as char);
                }
                byte => {
                    out.push_str(&format!("%{:02X}", byte));
                }
            }
        }
    }
    out
}

/// Server-side copies an object within an S3 account (same or different bucket).
pub async fn copy_object(
    client: &Client,
    src_bucket: &str,
    src_key: &str,
    dst_bucket: &str,
    dst_key: &str,
) -> Result<()> {
    let copy_source = encode_copy_source(src_bucket, src_key);
    client
        .copy_object()
        .copy_source(copy_source)
        .bucket(dst_bucket)
        .key(dst_key)
        .send()
        .await
        .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;
    Ok(())
}

/// Renames/moves an object via server-side CopyObject followed by DeleteObject.
pub async fn move_object(
    client: &Client,
    src_bucket: &str,
    src_key: &str,
    dst_bucket: &str,
    dst_key: &str,
) -> Result<()> {
    if src_bucket == dst_bucket && src_key == dst_key {
        return Ok(());
    }
    copy_object(client, src_bucket, src_key, dst_bucket, dst_key).await?;
    delete_keys(client, src_bucket, &[src_key.to_string()]).await?;
    Ok(())
}

/// Fetches object metadata via HeadObject.
pub async fn head_object(client: &Client, bucket: &str, key: &str) -> Result<ObjectProperties> {
    let resp = client
        .head_object()
        .bucket(bucket)
        .key(key)
        .send()
        .await
        .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;

    let mut metadata = BTreeMap::new();
    if let Some(map) = resp.metadata() {
        for (k, v) in map {
            metadata.insert(k.clone(), v.clone());
        }
    }

    Ok(ObjectProperties {
        content_type: resp.content_type().map(ToOwned::to_owned),
        content_length: resp.content_length().unwrap_or(0).max(0) as u64,
        etag: resp.e_tag().map(ToOwned::to_owned),
        last_modified: resp.last_modified().and_then(smithy_dt_to_utc),
        storage_class: resp.storage_class().map(|s| s.as_str().to_string()),
        cache_control: resp.cache_control().map(ToOwned::to_owned),
        content_encoding: resp.content_encoding().map(ToOwned::to_owned),
        version_id: resp.version_id().map(ToOwned::to_owned),
        metadata,
    })
}

/// Downloads up to `max_bytes` from the start of an object for fast inline preview.
pub async fn get_object_preview(
    client: &Client,
    bucket: &str,
    key: &str,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    if max_bytes == 0 {
        return Ok(Vec::new());
    }
    let range = format!("bytes=0-{}", max_bytes - 1);
    let resp = client
        .get_object()
        .bucket(bucket)
        .key(key)
        .range(range)
        .send()
        .await
        .map_err(|err| S3FastError::S3(format_sdk_error(&err)))?;

    let collected = resp
        .body
        .collect()
        .await
        .map_err(|err| S3FastError::S3(format!("Failed to read object preview: {err}")))?;
    Ok(collected.into_bytes().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_copy_source_escapes_special_chars_but_keeps_slashes() {
        assert_eq!(
            encode_copy_source("my-bucket", "folder/file name (1)+test.txt"),
            "my-bucket/folder/file%20name%20%281%29%2Btest.txt"
        );
        assert_eq!(
            encode_copy_source("bkt", "a/b/c_1-2.tar.gz"),
            "bkt/a/b/c_1-2.tar.gz"
        );
    }
}
