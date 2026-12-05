//! owner: read-only extraction operations and local asset publication contract;
//! allowed imports: URL, JSON and path types; forbidden imports: implementation
//! details and runtime state; callers/tests: native extraction and offline
//! provider fixture; verification: complete bundle fixture without network.
use serde_json::Value;
use std::path::Path;
use url::Url;

pub(crate) trait Transport: Sync {
    fn json(&self, url: Url) -> Result<Value, String>;
    fn image(&self, url: Url, path: &Path, format: &str) -> Result<(), String>;
}
