//! The file `--s3` names: the bucket a set of files keeps its bytes in, and
//! its keys, which are in no flag, since every process of the machine reads
//! another's flags.
//!
//! ```toml
//! endpoint = "https://storage.yandexcloud.net"
//! bucket = "app"
//! region = "ru-central1"
//! prefix = "prod/"
//! access_key = "YCAJE..."
//! secret_key = "YCMB..."
//! ```

use std::path::Path;

use serde::Deserialize;
use tinystore::blobs::{Addressing, S3};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    endpoint: String,
    bucket: String,
    region: Option<String>,
    prefix: Option<String>,
    addressing: Option<Style>,
    access_key: String,
    secret_key: String,
    /// How long an object stays once no file names it, `7d`.
    keep: Option<String>,
    #[serde(default)]
    adopt: bool,
}

/// Where requests name the bucket, `path` or `virtual`.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Style {
    Path,
    Virtual,
}

/// The bucket the file at `path` describes; an error never quotes the file,
/// whose line may hold the secret.
pub(crate) fn read(path: &Path) -> Result<S3, String> {
    let shown = path.display();
    let text = std::fs::read_to_string(path).map_err(|error| format!("--s3 {shown}: {error}"))?;
    let written: Written = toml::from_str(&text).map_err(|error| format!("--s3 {shown}: {}", why(&text, &error)))?;
    let mut bucket = S3::new(written.endpoint, written.bucket).keys(written.access_key, written.secret_key);
    if let Some(region) = written.region {
        bucket = bucket.region(region);
    }
    if let Some(prefix) = written.prefix {
        bucket = bucket.prefix(prefix);
    }
    if let Some(style) = written.addressing {
        bucket = bucket.addressing(match style {
            Style::Path => Addressing::Path,
            Style::Virtual => Addressing::Virtual,
        });
    }
    if let Some(keep) = written.keep {
        bucket = bucket.keep(crate::asked::span(&keep).map_err(|why| format!("--s3 {shown}: keep: {why}"))?);
    }
    Ok(if written.adopt { bucket.adopt() } else { bucket })
}

/// Why the file is not a bucket's, by its line and never by what it holds: a
/// parser names a field it does not know or misses, and else quotes a value.
fn why(text: &str, error: &toml::de::Error) -> String {
    let line = error.span().map_or(1, |span| text[..span.start.min(text.len())].matches('\n').count() + 1);
    let said = error.message();
    let names_a_field = said.starts_with("missing field") || said.starts_with("unknown field");
    let said = if names_a_field { said } else { "not a value of its field" };
    format!("line {line}: {said}")
}

#[cfg(test)]
mod tests {
    use super::*;

    // contract: SEC-09
    #[test]
    fn a_buckets_file_is_read_whole_and_an_error_never_quotes_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s3.toml");
        let good = "endpoint = \"https://s3\"\nbucket = \"app\"\naccess_key = \"AK\"\nsecret_key = \"hush\"\nkeep = \"1d\"\naddressing = \"virtual\"\n";
        std::fs::write(&file, good).unwrap();
        let shown = format!("{:?}", read(&file).unwrap());
        assert!(shown.contains("86400s") && shown.contains("Virtual") && !shown.contains("hush"), "{shown}");
        for bad in [
            "secret_key = hush",
            "secret_key = \"hush\"",
            "secret_key = [\"hush\"]",
            "secret = \"hush\"",
            "addressing = \"hush\"",
        ] {
            std::fs::write(&file, bad).unwrap();
            let error = read(&file).unwrap_err();
            assert!(error.contains("s3.toml") && !error.contains("hush"), "{error}");
        }
    }
}
