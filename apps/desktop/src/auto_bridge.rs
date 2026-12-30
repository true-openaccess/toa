//! Explicit, one-shot desktop bridge startup. Normal GUI launches do not read
//! bridge credentials or open a socket.
use serde_json::{json, Value};
use std::{ffi::OsString, io::Write, path::PathBuf};

#[derive(Default)]
pub struct Launch {
    pub port: u16,
    pub key: Option<String>,
    pub input: Option<PathBuf>,
    file: Option<PathBuf>,
}

impl Launch {
    pub fn parse(mut args: impl Iterator<Item = OsString>, env_key: Option<String>) -> Result<Self, String> {
        let mut launch = Self::default();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or("Missing option value");
            match arg.to_str() {
                Some("--port") => launch.port = value()?.to_str().and_then(|p| p.parse().ok()).ok_or("Invalid port")?,
                Some("--key") => launch.key = Some(value()?.into_string().map_err(|_| "Invalid key")?),
                Some("--url-file") => launch.file = Some(value()?.into()),
                Some(flag) if flag.starts_with('-') => return Err("Unknown bridge option".into()),
                _ if launch.input.is_none() => launch.input = Some(arg.into()),
                _ => return Err("Expected at most one library path".into()),
            }
        }
        launch.key = env_key.or(launch.key);
        if launch.key.as_deref().is_some_and(|key| !toa_viewer_serve::valid_key(key)) {
            return Err("Expected an 8..128 character bridge key (letters, digits, _ or -)".into());
        }
        Ok(launch)
    }

    pub fn announce(&self, info: &Value) -> std::io::Result<()> {
        let port = &info["port"];
        let mut message = json!({"ok":true,"port":port,"url":format!("http://127.0.0.1:{port}")});
        if let Some(path) = &self.file {
            let mut options = std::fs::OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            message["key"] = info["key"].clone();
            options.open(path)?.write_all(message.to_string().as_bytes())?;
        } else {
            let mut out = std::io::stdout().lock();
            writeln!(out, "{message}")?;
            out.flush()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_input_and_environment_key() {
        let parse = |args: &[&str]| Launch::parse(args.iter().map(OsString::from), Some("from-env".into()));
        let launch =
            parse(&["--port", "9876", "--key", "from-cli", "--url-file", "connection.json", "a.source.jsonl"]).unwrap();
        assert_eq!(launch.port, 9876);
        assert_eq!(launch.input, Some("a.source.jsonl".into()));
        assert_eq!(launch.key.as_deref(), Some("from-env"));
        assert!(parse(&[]).unwrap().input.is_none());
        assert!(parse(&["--port", "65536"]).is_err());
        assert!(parse(&["one", "two"]).is_err());
        assert!(Launch::parse(["--key", "bad"].map(OsString::from).into_iter(), None).is_err());
    }
}
