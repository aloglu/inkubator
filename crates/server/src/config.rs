//! Server settings. Each comes from a command-line option, else an environment
//! variable (the Docker way), else a default.

use std::net::IpAddr;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    pub data_dir: PathBuf,
    /// A folder to serve the web interface from instead of the copy built into
    /// the program (for development).
    pub web_dir: Option<PathBuf>,
    pub host: IpAddr,
    pub port: u16,
}

impl Config {
    /// Reads settings through `get`, which answers for environment variable
    /// names (command-line options are passed in under the same names).
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let get = |key: &str| get(key).filter(|value| !value.trim().is_empty());
        let port = match get("PORT").or_else(|| get("INKUBATOR_PORT")) {
            None => 8080,
            Some(raw) => raw
                .trim()
                .parse()
                .map_err(|_| format!("The port must be a number such as 8080, not {raw:?}."))?,
        };
        let host = match get("INKUBATOR_HOST") {
            None => IpAddr::from([127, 0, 0, 1]),
            Some(raw) => raw.trim().parse().map_err(|_| {
                format!("The host must be an IP address such as 127.0.0.1, not {raw:?}.")
            })?,
        };
        let data_dir = get("INKUBATOR_DATA_DIR")
            .or_else(|| get("DATA_DIR"))
            .map(PathBuf::from)
            .unwrap_or_else(default_data_dir);

        Ok(Self {
            data_dir,
            web_dir: get("INKUBATOR_WEB_DIR").map(PathBuf::from),
            host,
            port,
        })
    }
}

/// Where the plain program keeps its data unless told otherwise:
/// `~/.local/share/Inkubator`, `~/Library/Application Support/Inkubator` or
/// `%APPDATA%\Inkubator`.
pub fn default_data_dir() -> PathBuf {
    dirs::data_dir()
        .map(|dir| dir.join("Inkubator"))
        .unwrap_or_else(|| PathBuf::from("inkubator-data"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(vars: &[(&str, &str)]) -> Result<Config, String> {
        Config::from_lookup(|key| {
            vars.iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn defaults_need_no_settings() {
        let config = config(&[]).unwrap();
        assert_eq!(config.port, 8080);
        assert_eq!(
            config.host,
            IpAddr::from([127, 0, 0, 1]),
            "this computer only"
        );
    }

    #[test]
    fn bad_ports_and_hosts_are_reported() {
        assert!(config(&[("PORT", "eighty")]).is_err());
        assert!(config(&[("INKUBATOR_HOST", "home")]).is_err());
        let open = config(&[("INKUBATOR_HOST", "0.0.0.0"), ("PORT", "9000")]).unwrap();
        assert_eq!((open.host, open.port), (IpAddr::from([0, 0, 0, 0]), 9000));
    }
}
