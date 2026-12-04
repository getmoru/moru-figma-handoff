//! owner: validated asset file publication; allowed imports: reader, MIME
//! metadata and local filesystem; forbidden imports: origin or credential
//! handling; callers/tests: Figma HTTP; verification: byte and atomicity tests.
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

pub(crate) enum AssetFormat {
    Png,
    Jpg,
    Svg,
    Pdf,
}

impl AssetFormat {
    pub(crate) fn parse(name: &str) -> Result<Self, &'static str> {
        match name.to_ascii_lowercase().as_str() {
            "png" => Ok(Self::Png),
            "jpg" | "jpeg" => Ok(Self::Jpg),
            "svg" => Ok(Self::Svg),
            "pdf" => Ok(Self::Pdf),
            _ => Err("Unsupported rendered asset format."),
        }
    }

    pub(crate) fn validate_type(&self, mime: Option<&str>) -> Result<(), &'static str> {
        let mime = mime
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let matches = match self {
            Self::Png => mime == "image/png",
            Self::Jpg => mime == "image/jpeg",
            Self::Svg => matches!(
                mime.as_str(),
                "image/svg+xml" | "text/xml" | "application/xml"
            ),
            Self::Pdf => mime == "application/pdf",
        };
        if matches || mime.is_empty() || mime == "application/octet-stream" {
            Ok(())
        } else {
            Err("Figma asset returned an unexpected content type.")
        }
    }

    fn matches_signature(&self, bytes: &[u8]) -> bool {
        match self {
            Self::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            Self::Jpg => bytes.starts_with(b"\xff\xd8\xff"),
            Self::Pdf => bytes.starts_with(b"%PDF-"),
            Self::Svg => {
                let start = bytes
                    .iter()
                    .position(|b| !b"\xef\xbb\xbf\0\t\r\n ".contains(b))
                    .unwrap_or(bytes.len());
                let prefix = bytes[start..].to_ascii_lowercase();
                prefix.starts_with(b"<svg")
                    || (prefix.starts_with(b"<?xml")
                        && prefix.windows(4).any(|word| word == b"<svg"))
            }
        }
    }

    pub(crate) fn publish(
        &self,
        path: &Path,
        reader: impl Read,
        limit: u64,
    ) -> Result<(), &'static str> {
        const FILE_ERROR: &str = "Figma asset download failed (filesystem error).";
        const LIMIT_ERROR: &str = "Figma asset exceeded the configured size limit.";
        let parent = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(|_| FILE_ERROR)?;
        let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|_| FILE_ERROR)?;
        let mut reader = reader.take(limit + 1);
        let mut prefix = Vec::with_capacity(512);
        reader
            .by_ref()
            .take(512)
            .read_to_end(&mut prefix)
            .map_err(|_| "Figma asset download failed (network error).")?;
        if prefix.len() as u64 > limit {
            return Err(LIMIT_ERROR);
        }
        if !self.matches_signature(&prefix) {
            return Err("Figma asset content did not match the requested format.");
        }
        file.write_all(&prefix).map_err(|_| FILE_ERROR)?;
        std::io::copy(&mut reader, &mut file)
            .map_err(|_| "Figma asset download failed (stream error).")?;
        if reader.limit() == 0 {
            return Err(LIMIT_ERROR);
        }
        file.persist(path).map_err(|_| FILE_ERROR)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_or_oversize_download_leaves_existing_file_and_cleans_staging() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("render.png");
        fs::write(&path, b"old").unwrap();
        for (bytes, limit) in [
            (b"invalid".as_slice(), 50),
            (b"\x89PNG\r\n\x1a\n123".as_slice(), 9),
        ] {
            assert!(AssetFormat::Png.publish(&path, bytes, limit).is_err());
            assert_eq!(fs::read(&path).unwrap(), b"old");
            assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
        }
        AssetFormat::Png
            .publish(&path, b"\x89PNG\r\n\x1a\n".as_slice(), 8)
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"\x89PNG\r\n\x1a\n");
        assert!(AssetFormat::Png.validate_type(Some("text/html")).is_err());
    }
}
