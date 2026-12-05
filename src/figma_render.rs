//! owner: resolve and download Figma frames and assets; allowed imports:
//! bounded provider callbacks, render planning and bundle file publication;
//! forbidden imports: credential access and provider mutation; callers/tests:
//! native extraction and offline renderer fixtures; verification: ordering,
//! warnings, portable paths and per-format asset fallback.
use crate::{
    figma_bundle_file::BundleFile, figma_transport::Transport, python_json::Number,
    python_text::PythonText, target::Target,
};
use serde_json::{json, Map, Value};
use std::{
    ffi::CStr,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};
use url::Url;

#[path = "figma_render_assets.rs"]
mod assets;

pub(crate) struct Renderer<'a> {
    pub(crate) transport: &'a dyn Transport,
    pub(crate) key: &'a str,
    pub(crate) root: &'a Path,
}

struct ImageBatch<'a> {
    ids: &'a [String],
    names: &'a Map<String, Value>,
    directory: &'a str,
    format: &'a str,
    scale: f64,
    raw: &'static CStr,
}

impl Renderer<'_> {
    pub(crate) fn frames(
        &self,
        documents: &Map<String, Value>,
        format: &str,
        scale: f64,
        warnings: &mut Vec<String>,
    ) -> Result<Map<String, Value>, String> {
        let mut ids = Vec::new();
        let mut names = Map::new();
        for (id, document) in documents {
            if matches!(
                document["type"].as_str(),
                Some(
                    "FRAME"
                        | "COMPONENT"
                        | "COMPONENT_SET"
                        | "INSTANCE"
                        | "GROUP"
                        | "SECTION"
                        | "RECTANGLE"
                )
            ) {
                ids.push(id.clone());
                names.insert(
                    id.clone(),
                    document.get("name").cloned().unwrap_or_else(|| json!(id)),
                );
            }
        }
        self.images(
            ImageBatch {
                ids: &ids,
                names: &names,
                directory: "frames",
                format,
                scale,
                raw: c"image-response.json",
            },
            warnings,
        )
    }

    pub(crate) fn assets(
        &self,
        candidates: &[Value],
        scale: f64,
        cap: Option<usize>,
        warnings: &mut Vec<String>,
    ) -> Result<Map<String, Value>, String> {
        assets::render(self, candidates, scale, cap, warnings)
    }

    fn images(
        &self,
        spec: ImageBatch<'_>,
        warnings: &mut Vec<String>,
    ) -> Result<Map<String, Value>, String> {
        let ids: Vec<_> = spec
            .ids
            .iter()
            .map(|id| normalized(id).ok_or("Figma render request contained an invalid node id."))
            .collect::<Result<_, _>>()?;
        if ids.is_empty() {
            return Ok(Map::new());
        }
        let requests = ids
            .chunks(100)
            .map(|batch| self.image_url(batch, spec.format, spec.scale))
            .collect::<Result<Vec<_>, _>>()?;
        let resolutions = parallel_ordered(&requests, 4, |url| self.transport.json(url.clone()))?;
        let mut urls = Map::new();
        for response in resolutions {
            match response {
                Err(error) => warnings.push(format!("Render API failed: {error}")),
                Ok(response) => match response.get("images") {
                    None => {}
                    Some(Value::Object(images)) => {
                        for (id, url) in images {
                            let id = Target::normalize(id).unwrap_or_else(|| id.clone());
                            urls.insert(id, url.as_str().map_or(Value::Null, |url| json!(url)));
                        }
                    }
                    Some(_) => {
                        warnings.push("Render API returned a malformed images object.".into())
                    }
                },
            }
        }
        let mut downloadable = Vec::new();
        let mut report = Map::new();
        for (id, url) in &urls {
            let url = url.as_str().filter(|url| !url.is_empty());
            report.insert(id.clone(), json!({"rendered":url.is_some()}));
            if let Some(url) = url {
                downloadable.push((id, url));
            } else {
                warnings.push(format!("Figma did not render image for node {id}."));
            }
        }
        BundleFile::write_json(&self.root.join("raw"), spec.raw, &Value::Object(report))
            .map_err(|error| error.to_string())?;
        let downloads =
            parallel_ordered(&downloadable, 8, |(id, url)| self.download(id, url, &spec))?;
        let mut result = Map::new();
        for ((id, _), download) in downloadable.into_iter().zip(downloads) {
            match download {
                Ok(path) => {
                    result.insert(id.clone(), json!(path));
                }
                Err(error) => {
                    warnings.push(format!("Image download failed for node {id}: {error}"))
                }
            }
        }
        Ok(result)
    }

    fn image_url(&self, ids: &[String], format: &str, scale: f64) -> Result<Url, String> {
        let mut url =
            Url::parse("https://api.figma.com/v1/images/").map_err(|err| err.to_string())?;
        url.path_segments_mut()
            .map_err(|()| "Invalid Figma render URL.")?
            .pop_if_empty()
            .push(self.key);
        let mut query = url.query_pairs_mut();
        query
            .append_pair("ids", &ids.join(","))
            .append_pair("format", format);
        if matches!(format, "png" | "jpg") {
            query.append_pair("scale", &Number::float(scale));
        }
        drop(query);
        Ok(url)
    }

    fn download(&self, id: &str, url: &str, spec: &ImageBatch<'_>) -> Result<PathBuf, String> {
        let name = spec.names.get(id).and_then(Value::as_str).unwrap_or(id);
        let safe_id = normalized(id)
            .ok_or("Figma render returned an invalid node id.")?
            .replace(':', "-")
            .replace(';', "_");
        let path = Path::new(spec.directory).join(format!(
            "{}__{safe_id}.{}",
            Target::slug(name),
            spec.format
        ));
        let output = self.root.join(&path);
        if let Ok(metadata) = output.symlink_metadata() {
            if metadata.file_type().is_symlink() {
                return Err("Generated asset path escaped the output directory.".into());
            }
        }
        let url = Url::parse(url).map_err(|_| "Invalid Figma asset URL.")?;
        self.transport.image(url, &output, spec.format)?;
        Ok(path)
    }
}

fn normalized(id: &str) -> Option<String> {
    let id = Target::normalize(id)?;
    let digits = |part: &str| !part.is_empty() && part.chars().all(PythonText::decimal);
    id.split(';')
        .all(|part| {
            part.strip_prefix('I')
                .unwrap_or(part)
                .split_once(':')
                .is_some_and(|(a, b)| digits(a) && digits(b))
        })
        .then_some(id)
}

fn parallel_ordered<T: Sync, R: Send>(
    input: &[T],
    workers: usize,
    call: impl Fn(&T) -> R + Sync,
) -> Result<Vec<R>, String> {
    let cursor = AtomicUsize::new(0);
    thread::scope(|scope| {
        let workers: Vec<_> = (0..workers.min(input.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut finished = Vec::new();
                    loop {
                        let index = cursor.fetch_add(1, Ordering::Relaxed);
                        let Some(value) = input.get(index) else { break };
                        finished.push((index, call(value)));
                    }
                    finished
                })
            })
            .collect();
        let mut ordered = Vec::with_capacity(input.len());
        for worker in workers {
            ordered.extend(
                worker
                    .join()
                    .map_err(|_| "Figma rendering worker failed.")?,
            );
        }
        ordered.sort_unstable_by_key(|(index, _)| *index);
        Ok(ordered.into_iter().map(|(_, value)| value).collect())
    })
}
