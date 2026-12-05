//! owner: common Figma text-style fields; allowed imports: ordered JSON and
//! rounding; forbidden imports: file writes, network and credentials;
//! callers/tests: named styles, text runs and text-style counts; verification:
//! complete summary parity over text overrides.
use super::number::round_number;
use crate::python_json::{Object, Value};

pub(super) fn project(base: &Object, overrides: Option<&Object>) -> Option<Object> {
    let mut style = Object::new();
    for (field, rounded) in [
        ("fontFamily", false),
        ("fontPostScriptName", false),
        ("fontWeight", false),
        ("fontSize", true),
        ("italic", false),
        ("lineHeightPx", true),
        ("lineHeightPercent", true),
        ("lineHeightPercentFontSize", true),
        ("lineHeightUnit", false),
        ("letterSpacing", true),
        ("letterSpacingUnit", false),
        ("paragraphSpacing", true),
        ("textCase", false),
        ("textAlignHorizontal", false),
        ("textAlignVertical", false),
        ("textAutoResize", false),
        ("textDecoration", false),
        ("textTruncation", false),
        ("maxLines", false),
    ] {
        let value = overrides
            .and_then(|fields| fields.get(field))
            .or_else(|| base.get(field))
            .unwrap_or(&Value::Null);
        let projected = if rounded {
            match value {
                Value::Number(value) => Value::Number(round_number(value)?),
                _ => Value::Null,
            }
        } else {
            value.clone()
        };
        style.insert(field.into(), projected);
    }
    Some(style)
}
