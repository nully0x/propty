use std::net::{IpAddr, SocketAddr};

use clap::Parser;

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
}

impl Config {
    pub fn listen_address(&self) -> SocketAddr {
        SocketAddr::new(self.host, self.port)
    }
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
}
