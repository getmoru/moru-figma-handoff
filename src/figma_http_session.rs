//! owner: authenticate extractor JSON calls and isolate unsigned downloads;
//! allowed imports: existing HTTPS client and transport interface;
//! forbidden imports: credential stores and provider writes; callers/tests:
//! live extractor and native transport probes; verification: origin and error fixtures.
use super::{AssetFormat, FigmaHttp, ASSET_LIMIT};
use crate::figma_transport::Transport;
use serde_json::Value;
use std::path::Path;
use url::Url;

pub(crate) struct FigmaSession<'a> {
    http: FigmaHttp,
    token: &'a str,
}

impl<'a> FigmaSession<'a> {
    pub(crate) fn new(token: &'a str, timeout: u64) -> Self {
        Self {
            http: FigmaHttp::configured(timeout, 2),
            token,
        }
    }
}

impl Transport for FigmaSession<'_> {
    fn json(&self, url: Url) -> Result<Value, String> {
        let mut result = self.http.get_json(url, self.token)?;
        if let Some(status) = result["status"].as_u64() {
            return Err(format!("Figma API failed ({status})."));
        }
        Ok(result["data"].take())
    }

    fn image(&self, url: Url, path: &Path, format: &str) -> Result<(), String> {
        let format = AssetFormat::parse(format)?;
        let result = self.http.download(url, path, format, ASSET_LIMIT)?;
        if let Some(status) = result["status"].as_u64() {
            return Err(format!("Figma asset download failed ({status})."));
        }
        Ok(())
    }
}
