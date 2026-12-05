//! owner: offline summary validation input/output; allowed imports: filesystem,
//! JSON, validation, coverage and report; forbidden imports: provider/network;
//! callers/tests: CLI dispatch and Python parity fixtures; verification: CLI tests.
use crate::{
    figma_coverage::FigmaCoverage,
    figma_validation::FigmaValidation,
    figma_validation_report::FigmaReport,
    python_input_file::{FileRead, PythonInputFile},
    python_json::{InputDiagnostic, PythonJson},
    python_text::PythonUtf8,
    text::Text,
};
use std::{ffi::OsString, path::Path};

const MAX_SUMMARY: u64 = crate::MAX_HANDOFF_BYTES as u64;

pub(crate) fn run(args: &[OsString]) -> (u8, String, String) {
    let [path] = args else {
        return (
            2,
            String::new(),
            "usage: moru-figma-handoff validate <design-summary.json>\n".into(),
        );
    };
    match read(Path::new(path)).and_then(|bytes| validate(&bytes)) {
        Ok(report) => report,
        Err(error) => (
            2,
            String::new(),
            format!("ERROR: cannot read summary: {error}\n"),
        ),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    match PythonInputFile::read(path.as_os_str(), MAX_SUMMARY, true) {
        Some(FileRead::Bytes(bytes)) => Ok(bytes),
        Some(FileRead::Error(error)) => Err(error),
        Some(FileRead::TooLarge) => Err("summary exceeds 64 MiB".into()),
        None => Err("expected a readable regular summary file".into()),
    }
}

fn validate(bytes: &[u8]) -> Result<(u8, String, String), String> {
    let json = Text::universal_newlines(PythonUtf8::decode(bytes)?);
    let summary = match PythonJson::parse_with_diagnostic(&json, None, None) {
        Ok(Some(summary)) => summary,
        Ok(None) => return Err("unsupported JSON input".into()),
        Err(InputDiagnostic::Syntax(error)) => return Err(error),
        Err(InputDiagnostic::IntegerLimit {
            limit,
            digits,
            builder_text,
        }) => {
            return Err(builder_text
                .unwrap_or_else(|| format!("integer has {digits} digits, limit is {limit}")));
        }
    };
    let problems = FigmaValidation::validate(&summary).ok_or("unsupported summary structure")?;
    let coverage = FigmaCoverage::compute(&summary).ok_or("unsupported coverage values")?;
    let mut report =
        FigmaReport::render(&coverage, &problems).ok_or("unsupported coverage report")?;
    report.push('\n');
    Ok((u8::from(!problems.is_empty()), report, String::new()))
}
