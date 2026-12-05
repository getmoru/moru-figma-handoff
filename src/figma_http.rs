//! owner: Figma HTTPS requests and redirects; allowed imports: bounded HTTP,
//! URL policy and asset publisher; forbidden imports: credential files,
//! provider mutations and caller transcripts; callers/tests: native bridge;
//! verification: redirect, retry and validation fixtures.
use crate::{
    figma_flow::{metadata, FigmaFlow},
    figma_http_asset::AssetFormat,
    figma_http_origin::Origin,
    figma_render_batches,
};
use serde_json::{json, Value};
use std::{
    io::Read,
    path::Path,
    thread,
    time::{Duration, SystemTime},
};
use ureq::{
    http::{header, HeaderValue, Response},
    unversioned::transport::DefaultConnector,
    Agent, Body,
};
use url::Url;

const API_LIMIT: u64 = 16 * 1024 * 1024;
const ASSET_LIMIT: u64 = 64 * 1024 * 1024;
const USER_AGENT: &str = "moru-core-figma-handoff/1.0";
const REDIRECT_LIMIT: usize = 5;

pub(crate) struct FigmaHttp {
    agent: Agent,
    retries: u64,
}

#[path = "figma_http_session.rs"]
pub(crate) mod session;

impl FigmaHttp {
    fn configured(timeout: u64, retries: u64) -> Self {
        let config = Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(timeout)))
            .build();
        Self {
            agent: Agent::with_parts(config, DefaultConnector::default(), Origin),
            retries,
        }
    }

    pub(crate) fn run(input: &Value) -> Result<Value, &'static str> {
        let mode = input["mode"].as_str().ok_or("Invalid Figma request.")?;
        let timeout = input["timeout"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or("Invalid Figma timeout.")?;
        let retries = input["retries"]
            .as_u64()
            .filter(|n| *n <= 8)
            .ok_or("Invalid Figma retry count.")?;
        let http = Self::configured(timeout, retries);
        let url = || {
            Url::parse(input["url"].as_str().ok_or("Invalid Figma URL.")?)
                .map_err(|_| "Invalid Figma URL.")
        };
        match mode {
            "flow" => http.flow(input),
            "metadata" => {
                let token = input["token"].as_str().ok_or("Missing Figma token.")?;
                metadata::collect(input, |url| {
                    let mut response = http.get_json(url, token).map_err(str::to_owned)?;
                    if let Some(status) = response["status"].as_u64() {
                        return Err(format!("Figma API failed ({status})."));
                    }
                    Ok(response["data"].take())
                })
            }
            "render-batches" => {
                let token = input["token"].as_str().ok_or("Missing Figma token.")?;
                figma_render_batches::resolve(&input["urls"], |url| http.get_json(url, token))
            }
            "api" => http.get_json(
                url()?,
                input["token"].as_str().ok_or("Missing Figma token.")?,
            ),
            "asset" => {
                let path = input["output"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Invalid output path.")?;
                let format = AssetFormat::parse(input["format"].as_str().unwrap_or(""))?;
                let limit = input["maxBytes"]
                    .as_u64()
                    .filter(|n| (1..=ASSET_LIMIT).contains(n))
                    .ok_or("Invalid Figma asset size limit.")?;
                http.download(url()?, Path::new(path), format, limit)
            }
            _ => Err("Invalid Figma request."),
        }
    }

    fn flow(&self, input: &Value) -> Result<Value, &'static str> {
        let key = input["fileKey"].as_str().ok_or("Invalid Figma file key.")?;
        let start = input["startNodeId"]
            .as_str()
            .ok_or("Invalid Figma node id.")?;
        let depth = input["maxFlowDepth"]
            .as_u64()
            .ok_or("Invalid Figma flow depth.")?;
        let token = input["token"].as_str().ok_or("Missing Figma token.")?;
        let data = FigmaFlow::fetch(key, start, depth, |url| {
            let mut result = self.get_json(url, token).map_err(str::to_owned)?;
            if let Some(status) = result["status"].as_u64() {
                return Err(format!("Figma API failed ({status})."));
            }
            Ok(result["data"].take())
        })?;
        Ok(json!({"flow": data}))
    }

    fn get_json(&self, url: Url, token: &str) -> Result<Value, &'static str> {
        Origin::check(&url, true)?;
        if token.is_empty() {
            return Err("Missing Figma token.");
        }
        let mut value = HeaderValue::from_str(token).map_err(|_| "Invalid Figma token header.")?;
        value.set_sensitive(true);
        let response = self.get(url, Some(value))?;
        if !response.status().is_success() {
            return Ok(json!({"status": response.status().as_u16()}));
        }
        let mut payload = Vec::new();
        response
            .into_body()
            .into_reader()
            .take(API_LIMIT + 1)
            .read_to_end(&mut payload)
            .map_err(|_| "Figma API request failed (network error).")?;
        if payload.len() as u64 > API_LIMIT {
            return Err("Figma response exceeded the configured size limit.");
        }
        let parsed: Value =
            serde_json::from_slice(&payload).map_err(|_| "Figma API returned invalid JSON.")?;
        if !parsed.is_object() {
            return Err("Figma API returned a non-object JSON response.");
        }
        Ok(json!({"data": parsed}))
    }

    fn download(
        &self,
        url: Url,
        path: &Path,
        format: AssetFormat,
        limit: u64,
    ) -> Result<Value, &'static str> {
        let response = self.get(url, None)?;
        if !response.status().is_success() {
            return Ok(json!({"status": response.status().as_u16()}));
        }
        let headers = response.headers();
        if let Some(size) = headers.get(header::CONTENT_LENGTH) {
            let size: u64 = size
                .to_str()
                .ok()
                .and_then(|s| s.parse().ok())
                .ok_or("Figma asset returned an invalid Content-Length.")?;
            if size > limit {
                return Err("Figma asset exceeded the configured size limit.");
            }
        }
        let mime = headers
            .get(header::CONTENT_TYPE)
            .map(HeaderValue::to_str)
            .transpose()
            .map_err(|_| "Figma asset returned an unexpected content type.")?;
        format.validate_type(mime)?;
        format.publish(path, response.into_body().into_reader(), limit)?;
        Ok(json!({"downloaded": true}))
    }

    fn get(&self, origin: Url, token: Option<HeaderValue>) -> Result<Response<Body>, &'static str> {
        for attempt in 0..=self.retries {
            let result = self.follow(origin.clone(), token.as_ref())?;
            match result {
                Ok(response)
                    if attempt == self.retries
                        || !matches!(response.status().as_u16(), 429 | 500 | 502 | 503 | 504) =>
                {
                    return Ok(response);
                }
                Ok(response) => thread::sleep(Self::delay(
                    response.headers().get(header::RETRY_AFTER),
                    attempt,
                    SystemTime::now(),
                )),
                Err(()) if attempt != self.retries => {
                    thread::sleep(Self::delay(None, attempt, SystemTime::now()))
                }
                Err(()) => break,
            }
        }
        Err(if token.is_some() {
            "Figma API request failed (network error)."
        } else {
            "Figma asset download failed (network error)."
        })
    }

    fn follow(
        &self,
        mut url: Url,
        token: Option<&HeaderValue>,
    ) -> Result<Result<Response<Body>, ()>, &'static str> {
        for _ in 0..=REDIRECT_LIMIT {
            Origin::check(&url, token.is_some())?;
            let mut request = self
                .agent
                .get(url.as_str())
                .header(header::USER_AGENT, USER_AGENT);
            if let Some(token) = token {
                request = request.header("x-figma-token", token.clone());
            }
            let response = match request.call() {
                Ok(response) => response,
                Err(_) => return Ok(Err(())),
            };
            if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                return Ok(Ok(response));
            }
            let location = response
                .headers()
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or("Figma response returned an invalid redirect.")?;
            url = Self::redirect(&url, location, token.is_some())?;
        }
        Err("Figma request exceeded the redirect limit.")
    }

    fn redirect(base: &Url, location: &str, authenticated: bool) -> Result<Url, &'static str> {
        let target = base
            .join(location)
            .map_err(|_| "Figma response returned an invalid redirect.")?;
        Origin::check(&target, authenticated)?;
        Ok(target)
    }

    fn delay(header: Option<&HeaderValue>, attempt: u64, now: SystemTime) -> Duration {
        let fallback = 1.5 * (attempt + 1) as f64;
        let delay = header
            .and_then(|value| value.to_str().ok())
            .and_then(|value| {
                value
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .or_else(|| {
                        let time = httpdate::parse_http_date(value).ok()?;
                        time.duration_since(now)
                            .ok()
                            .map(|duration| duration.as_secs_f64())
                    })
            })
            .unwrap_or(fallback);
        Duration::from_secs_f64(delay.max(fallback).min(8.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects_apply_the_same_boundary_before_sending() {
        let base = Url::parse("https://api.figma.com/v1/files/a").unwrap();
        assert_eq!(
            FigmaHttp::redirect(&base, "../styles", true)
                .unwrap()
                .as_str(),
            "https://api.figma.com/v1/styles"
        );
        assert!(FigmaHttp::redirect(&base, "//images.example.com/file", true).is_err());
        assert!(FigmaHttp::redirect(&base, "https://127.0.0.1/file", false).is_err());
        assert!(FigmaHttp::redirect(&base, "//images.example.com/file", false).is_ok());
    }

    #[test]
    fn retry_after_respects_a_small_upper_bound() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
        let future =
            HeaderValue::from_str(&httpdate::fmt_http_date(now + Duration::from_secs(4))).unwrap();
        assert_eq!(
            FigmaHttp::delay(Some(&future), 0, now),
            Duration::from_secs(4)
        );
        assert_eq!(
            FigmaHttp::delay(Some(&HeaderValue::from_static("90")), 0, now),
            Duration::from_secs(8)
        );
        assert_eq!(
            FigmaHttp::delay(Some(&HeaderValue::from_static("NaN")), 0, now),
            Duration::from_millis(1500)
        );
    }
}
