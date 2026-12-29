use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use clap::{Parser, ValueEnum};

/// Where the uploaded files are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum StorageBackend {
    Local,
    S3,
}

/// The storage the server builds from its configuration.
#[derive(Clone, PartialEq, Eq)]
pub enum StorageSettings {
    Local {
        dir: PathBuf,
    },
    S3 {
        endpoint: String,
        bucket: String,
        region: String,
        access_key: String,
        secret_key: String,
    },
}

impl std::fmt::Debug for StorageSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StorageSettings::Local { dir } => f.debug_struct("Local").field("dir", dir).finish(),
            StorageSettings::S3 {
                endpoint,
                bucket,
                region,
                access_key,
                ..
            } => f
                .debug_struct("S3")
                .field("endpoint", endpoint)
                .field("bucket", bucket)
                .field("region", region)
                .field("access_key", access_key)
                .field("secret_key", &"***")
                .finish(),
        }
    }
}

/// Configuration from the environment; every value also has a flag. No
/// `Debug` derive: the database URL carries a password.
#[derive(Parser)]
#[command(
    name = "propty-server",
    about = "Serves the propty API and UI from one binary"
)]
pub struct Config {
    /// IP address to listen on. 0.0.0.0 reaches every interface; the default
    /// keeps the server private.
    #[arg(long, env = "HOST", default_value = "127.0.0.1")]
    pub host: IpAddr,

    /// Port to listen on.
    #[arg(long, env = "PORT", default_value = "4000", value_parser = clap::value_parser!(u16).range(1..))]
    pub port: u16,

    #[arg(long, env = "DATABASE_URL")]
    pub database_url: String,

    #[arg(long, env = "PROPTY_DB_MAX_CONNECTIONS", default_value_t = 10, value_parser = clap::value_parser!(u32).range(1..))]
    pub db_max_connections: u32,

    /// Add `Secure` to the session cookie. Set it behind TLS.
    #[arg(long, env = "COOKIE_SECURE", default_value_t = false)]
    pub cookie_secure: bool,

    /// Directory that holds uploaded files, one file per attachment.
    #[arg(long, env = "UPLOAD_DIR", default_value = "./data/uploads")]
    pub upload_dir: PathBuf,

    /// Where uploaded files are kept: the local folder, or an S3 bucket.
    #[arg(long, env = "STORAGE_BACKEND", value_enum, default_value_t = StorageBackend::Local)]
    pub storage_backend: StorageBackend,

    /// S3 API endpoint, such as `http://127.0.0.1:9000` for RustFS.
    #[arg(long, env = "S3_ENDPOINT")]
    pub s3_endpoint: Option<String>,

    /// S3 bucket; created at startup when it does not exist.
    #[arg(long, env = "S3_BUCKET", default_value = "propty")]
    pub s3_bucket: String,

    /// S3 region name.
    #[arg(long, env = "S3_REGION", default_value = "us-east-1")]
    pub s3_region: String,

    /// S3 access key.
    #[arg(long, env = "S3_ACCESS_KEY")]
    pub s3_access_key: Option<String>,

    /// S3 secret key.
    #[arg(long, env = "S3_SECRET_KEY")]
    pub s3_secret_key: Option<String>,
}

impl Config {
    pub fn listen_address(&self) -> SocketAddr {
        SocketAddr::new(self.host, self.port)
    }

    pub fn storage_settings(&self) -> anyhow::Result<StorageSettings> {
        match self.storage_backend {
            StorageBackend::Local => Ok(StorageSettings::Local {
                dir: self.upload_dir.clone(),
            }),
            StorageBackend::S3 => {
                let endpoint = required(&self.s3_endpoint, "S3_ENDPOINT", "--s3-endpoint")?;
                let access_key = required(&self.s3_access_key, "S3_ACCESS_KEY", "--s3-access-key")?;
                let secret_key = required(&self.s3_secret_key, "S3_SECRET_KEY", "--s3-secret-key")?;
                let bucket = self.s3_bucket.trim();
                if bucket.is_empty() {
                    anyhow::bail!("S3_BUCKET (--s3-bucket) must not be empty");
                }
                let region = self.s3_region.trim();
                if region.is_empty() {
                    anyhow::bail!("S3_REGION (--s3-region) must not be empty");
                }
                Ok(StorageSettings::S3 {
                    endpoint: endpoint.to_owned(),
                    bucket: bucket.to_owned(),
                    region: region.to_owned(),
                    access_key: access_key.to_owned(),
                    secret_key: secret_key.to_owned(),
                })
            }
        }
    }
}

fn required<'a>(value: &'a Option<String>, name: &str, flag: &str) -> anyhow::Result<&'a str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| anyhow::anyhow!("{name} ({flag}) is required when STORAGE_BACKEND is s3"))
}

/// Reads `.env` from the working directory, or the nearest parent that has
/// one, into the environment. A variable that is already set keeps its value,
/// so the environment wins over the file and a flag wins over both. A missing
/// file is not an error.
pub fn load_env_file() -> anyhow::Result<()> {
    match dotenvy::dotenv() {
        Ok(_) => Ok(()),
        Err(error) if error.not_found() => Ok(()),
        Err(dotenvy::Error::LineParse(_, column)) => {
            // The parser's own message quotes the line, which can hold the password.
            anyhow::bail!(".env holds a malformed line (column {column})")
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{CommandFactory, Parser};
    use std::net::Ipv4Addr;

    fn parse(extra: [&str; 2]) -> Result<Config, clap::Error> {
        Config::try_parse_from([
            "propty-server",
            "--database-url",
            "postgres://x",
            extra[0],
            extra[1],
        ])
    }

    #[test]
    fn host_and_port_form_the_listen_address() {
        let config = Config::try_parse_from([
            "propty-server",
            "--database-url",
            "postgres://x",
            "--host",
            "192.168.100.2",
            "--port",
            "4000",
            "--cookie-secure",
        ])
        .expect("a valid host and port");
        assert_eq!(
            config.listen_address(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 100, 2)), 4000)
        );
        assert!(config.cookie_secure, "the flag is read");
    }

    #[test]
    fn an_invalid_host_or_port_stops_startup_and_names_the_flag() {
        for (flag, value) in [
            ("--host", "localhost"),
            ("--host", ""),
            ("--port", "0"),
            ("--port", "65536"),
            ("--port", "x"),
        ] {
            let result = parse([flag, value]);
            let error = result
                .err()
                .unwrap_or_else(|| panic!("{flag} {value} must be rejected"));
            assert!(error.to_string().contains(flag), "{flag} {value}");
        }
    }

    #[test]
    fn uploads_go_to_a_local_folder_by_default_and_any_folder_on_request() {
        let config = Config::try_parse_from(["propty-server", "--database-url", "postgres://x"])
            .expect("defaults");
        assert_eq!(
            config.upload_dir,
            PathBuf::from("./data/uploads"),
            "no environment, no setup"
        );
        let config = parse(["--upload-dir", "/srv/propty/files"]).expect("a flag");
        assert_eq!(config.upload_dir, PathBuf::from("/srv/propty/files"));
    }

    #[test]
    fn the_server_is_private_by_default() {
        let command = Config::command();
        let host = command
            .get_arguments()
            .find(|a| a.get_id() == "host")
            .expect("host");
        let port = command
            .get_arguments()
            .find(|a| a.get_id() == "port")
            .expect("port");
        assert_eq!(
            host.get_default_values(),
            ["127.0.0.1"],
            "without HOST the server must not accept network connections"
        );
        assert_eq!(port.get_default_values(), ["4000"]);
    }

    #[test]
    fn storage_is_the_local_folder_unless_s3_is_chosen() {
        let config = Config::try_parse_from(["propty-server", "--database-url", "postgres://x"])
            .expect("defaults");
        assert_eq!(config.storage_backend, StorageBackend::Local);
        assert_eq!(
            config.storage_settings().expect("local settings"),
            StorageSettings::Local {
                dir: PathBuf::from("./data/uploads")
            }
        );
        let config = parse(["--upload-dir", "/srv/propty/files"]).expect("a flag");
        assert_eq!(
            config.storage_settings().expect("local settings"),
            StorageSettings::Local {
                dir: PathBuf::from("/srv/propty/files")
            }
        );
    }

    #[test]
    fn the_s3_backend_reads_every_setting_and_defaults_bucket_and_region() {
        let config = Config::try_parse_from([
            "propty-server",
            "--database-url",
            "postgres://x",
            "--storage-backend",
            "s3",
            "--s3-endpoint",
            "http://127.0.0.1:9000",
            "--s3-access-key",
            "propty",
            "--s3-secret-key",
            "propty-dev",
        ])
        .expect("the s3 settings");
        assert_eq!(
            config.storage_settings().expect("s3 settings"),
            StorageSettings::S3 {
                endpoint: "http://127.0.0.1:9000".into(),
                bucket: "propty".into(),
                region: "us-east-1".into(),
                access_key: "propty".into(),
                secret_key: "propty-dev".into(),
            }
        );
        let config = Config::try_parse_from([
            "propty-server",
            "--database-url",
            "postgres://x",
            "--storage-backend",
            "s3",
            "--s3-endpoint",
            "https://s3.example",
            "--s3-bucket",
            "photos",
            "--s3-region",
            "eu-west-2",
            "--s3-access-key",
            "k",
            "--s3-secret-key",
            "secret-value",
        ])
        .expect("the s3 settings");
        assert_eq!(
            config.storage_settings().expect("s3 settings"),
            StorageSettings::S3 {
                endpoint: "https://s3.example".into(),
                bucket: "photos".into(),
                region: "eu-west-2".into(),
                access_key: "k".into(),
                secret_key: "secret-value".into(),
            }
        );
    }

    #[test]
    fn the_s3_backend_refuses_to_start_without_a_required_setting() {
        let base = [
            "propty-server",
            "--database-url",
            "postgres://x",
            "--storage-backend",
            "s3",
            "--s3-endpoint",
            "http://127.0.0.1:9000",
            "--s3-access-key",
            "propty",
            "--s3-secret-key",
            "propty-dev",
        ];
        let without = |flag: &str| {
            let mut args: Vec<&str> = base.to_vec();
            let position = args.iter().position(|a| *a == flag).expect("the flag");
            args.drain(position..position + 2);
            Config::try_parse_from(args).expect("the rest parse")
        };
        for (flag, name) in [
            ("--s3-endpoint", "S3_ENDPOINT"),
            ("--s3-access-key", "S3_ACCESS_KEY"),
            ("--s3-secret-key", "S3_SECRET_KEY"),
        ] {
            let error = without(flag)
                .storage_settings()
                .expect_err("a missing setting");
            let message = format!("{error}");
            assert!(message.contains(name), "{flag}: {message}");
        }
        let config = Config::try_parse_from([
            "propty-server",
            "--database-url",
            "postgres://x",
            "--storage-backend",
            "s3",
            "--s3-endpoint",
            "",
            "--s3-access-key",
            "propty",
            "--s3-secret-key",
            "propty-dev",
        ])
        .expect("an empty endpoint parses");
        assert!(
            format!("{}", config.storage_settings().expect_err("empty")).contains("S3_ENDPOINT")
        );
    }
}
