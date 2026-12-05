//! owner: resolved extraction command inputs; allowed imports: local JSON
//! values; forbidden imports: I/O and provider APIs; callers/tests: parser and
//! native extractor; verification: CLI dry-run and synthetic extraction tests.
use serde_json::Value;

pub(crate) struct Plan {
    pub(crate) output: String,
    pub(crate) dry: bool,
    pub(crate) token_env: String,
    pub(crate) include_image_fills: bool,
    pub(crate) source_url: Value,
}
