//! owner: bounded concurrent Figma image URL resolution; allowed imports:
//! Figma URL policy, standard threads, JSON and URL types; forbidden imports:
//! file writes, credential stores and direct sockets; callers/tests: FigmaHttp
//! dispatch and offline batch fixtures; verification: overlap, order, and errors.
use crate::figma_http_origin::Origin;
use serde_json::{json, Value};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};
use url::Url;

const WORKERS: usize = 4;
const MAX_BATCHES: usize = 16;
const INVALID: &str = "Invalid Figma render batch request.";

pub(crate) fn resolve(
    input: &Value,
    fetch: impl Fn(Url) -> Result<Value, &'static str> + Sync,
) -> Result<Value, &'static str> {
    let values = input
        .as_array()
        .filter(|urls| (1..=MAX_BATCHES).contains(&urls.len()))
        .ok_or(INVALID)?;
    let urls = values
        .iter()
        .map(render_url)
        .collect::<Result<Vec<_>, _>>()?;
    let cursor = AtomicUsize::new(0);
    let mut ordered = vec![Value::Null; urls.len()];
    thread::scope(|scope| {
        let handles: Vec<_> = (0..WORKERS.min(urls.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut completed = Vec::new();
                    loop {
                        let index = cursor.fetch_add(1, Ordering::Relaxed);
                        let Some(url) = urls.get(index) else { break };
                        completed.push((index, receipt(fetch(url.clone()))));
                    }
                    completed
                })
            })
            .collect();
        for handle in handles {
            for (index, response) in handle.join().map_err(|_| "Figma render worker failed.")? {
                ordered[index] = response;
            }
        }
        Ok(json!({"batches": ordered}))
    })
}

fn render_url(value: &Value) -> Result<Url, &'static str> {
    let url = Url::parse(value.as_str().ok_or(INVALID)?).map_err(|_| INVALID)?;
    Origin::check(&url, true)?;
    if !url.path().starts_with("/v1/images/") || url.fragment().is_some() {
        return Err(INVALID);
    }
    Ok(url)
}

fn receipt(result: Result<Value, &'static str>) -> Value {
    let mut response = match result {
        Ok(response) => response,
        Err(error) => return json!({"error": error}),
    };
    if let Some(status) = response["status"].as_u64() {
        return json!({"error": format!("Figma API failed ({status}).")});
    }
    let images = response["data"]
        .as_object_mut()
        .and_then(|data| data.remove("images"));
    match images {
        None => json!({"images": {}}),
        Some(images) if images.is_object() => json!({"images": images}),
        Some(_) => json!({"malformed": true}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{Condvar, Mutex},
        time::Duration,
    };

    #[test]
    fn resolves_concurrently_and_retains_input_order_and_per_batch_errors() {
        let started = Mutex::new(0);
        let ready = Condvar::new();
        let urls = json!([
            "https://api.figma.com/v1/images/FILE?ids=1%3A1",
            "https://api.figma.com/v1/images/FILE?ids=1%3A2",
            "https://api.figma.com/v1/images/FILE?ids=1%3A3"
        ]);
        let result = resolve(&urls, |url| {
            let mut count = started.lock().unwrap();
            *count += 1;
            ready.notify_all();
            let (count, waited) = ready
                .wait_timeout_while(count, Duration::from_secs(2), |count| *count < 3)
                .unwrap();
            assert!(!waited.timed_out(), "render requests did not overlap");
            drop(count);
            match url.query() {
                Some("ids=1%3A1") => Ok(json!({"status": 429})),
                Some("ids=1%3A2") => Ok(json!({"data": {"images": {"1:2": null}}})),
                _ => Ok(json!({"data": {"images": null}})),
            }
        })
        .unwrap();
        assert_eq!(
            result["batches"],
            json!([
                {"error": "Figma API failed (429)."},
                {"images": {"1:2": null}},
                {"malformed": true}
            ])
        );
    }

    #[test]
    fn validates_every_url_before_any_fetch() {
        let urls = json!([
            "https://api.figma.com/v1/images/FILE?ids=1%3A1",
            "https://other.invalid/v1/images/FILE?ids=1%3A2"
        ]);
        assert!(resolve(&urls, |_| panic!("request must not run")).is_err());
    }
}
