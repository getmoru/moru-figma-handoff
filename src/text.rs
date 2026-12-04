//! Text and path helpers matching Python str/pathlib behaviour used by the subject.

/// One internal owner for the Python-compatible text/path operations.
pub struct Text;

impl Text {
    pub(crate) fn is_py_space(c: char) -> bool {
        c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
    }

    /// Python str.strip(): Unicode whitespace plus \x1c-\x1f.
    pub fn py_strip(s: &str) -> &str {
        s.trim_matches(Self::is_py_space)
    }

    /// Text-mode decoding in Python converts \r\n and \r to \n.
    pub fn universal_newlines(s: &str) -> String {
        s.replace("\r\n", "\n").replace('\r', "\n")
    }

    /// PurePosixPath string normalisation: duplicate slashes and "." segments
    /// vanish, ".." is kept, exactly two leading slashes are kept.
    pub fn norm_path(p: &str) -> String {
        let lead = p.bytes().take_while(|&b| b == b'/').count();
        let prefix = match lead {
            0 => "",
            2 => "//",
            _ => "/",
        };
        let parts: Vec<&str> = p
            .split('/')
            .filter(|s| !s.is_empty() && *s != ".")
            .collect();
        if parts.is_empty() {
            return if prefix.is_empty() {
                ".".to_string()
            } else {
                prefix.to_string()
            };
        }
        format!("{}{}", prefix, parts.join("/"))
    }
}
