//! Per-account proxy settings and connectivity test.
//!
//! A proxy URL is stored without embedded credentials: a proxy password
//! is a secret and must never be written to the JSON config in plaintext.
//! The connectivity test only opens a TCP connection to the proxy host
//! and, for HTTP proxies, sends a `CONNECT` probe to a well-known host
//! and reads the first response line. It never disables TLS and never
//! routes real account traffic through the proxy by itself.
//!
//! Routing is applied through WebKitGTK itself: each account has its
//! own `NetworkSession`, and the session gets
//! `NetworkProxyMode::Custom` with a `NetworkProxySettings` built from
//! the account's proxy URL. Changing the proxy re-applies the settings
//! to the existing session, so a reload picks it up. TLS is still
//! validated by WebKit; the proxy only carries the TCP connection.

use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

pub const PROXY_TEST_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyScheme {
    Http,
    Https,
    Socks5,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    pub scheme: ProxyScheme,
    pub host: String,
    pub port: u16,
}

impl ProxyConfig {
    pub fn parse(input: &str) -> Result<Self, String> {
        let input = input.trim();
        if input.is_empty() {
            return Err("proxy address is empty".to_owned());
        }
        let (scheme_text, rest) = input
            .split_once("://")
            .ok_or_else(|| "proxy must start with http://, https:// or socks5://".to_owned())?;
        let scheme = match scheme_text.to_ascii_lowercase().as_str() {
            "http" => ProxyScheme::Http,
            "https" => ProxyScheme::Https,
            "socks5" => ProxyScheme::Socks5,
            other => return Err(format!("unsupported proxy scheme: {other}")),
        };
        if rest.contains('@') {
            return Err(
                "proxy credentials are not stored: use a proxy without embedded credentials"
                    .to_owned(),
            );
        }
        let (host, port_text) = rest
            .rsplit_once(':')
            .ok_or_else(|| "proxy must include a port, for example 127.0.0.1:8080".to_owned())?;
        if host.trim().is_empty() {
            return Err("proxy host is empty".to_owned());
        }
        if host.contains('/') || host.contains('?') || host.contains('#') {
            return Err("proxy address must be host:port only, without a path".to_owned());
        }
        let port: u16 = port_text
            .parse()
            .map_err(|_| "proxy port must be a number from 1 to 65535".to_owned())?;
        if port == 0 {
            return Err("proxy port must be a number from 1 to 65535".to_owned());
        }
        Ok(Self {
            scheme,
            host: host.to_owned(),
            port,
        })
    }

    pub fn display(&self) -> String {
        let scheme = match self.scheme {
            ProxyScheme::Http => "http",
            ProxyScheme::Https => "https",
            ProxyScheme::Socks5 => "socks5",
        };
        format!("{scheme}://{}:{}", self.host, self.port)
    }
}

/// Test connectivity to the proxy. Returns `Ok(())` when the proxy
/// answered, otherwise a human-readable reason.
pub fn test_proxy(config: &ProxyConfig) -> Result<(), String> {
    let address = format!("{}:{}", config.host, config.port);
    let resolved: Vec<std::net::SocketAddr> = address
        .to_socket_addrs()
        .map_err(|_| format!("proxy host {} could not be resolved", config.host))?
        .collect();
    let target = resolved
        .first()
        .ok_or_else(|| format!("proxy host {} could not be resolved", config.host))?;
    let mut stream = TcpStream::connect_timeout(target, PROXY_TEST_TIMEOUT)
        .map_err(|error| format!("could not connect to proxy {address}: {error}"))?;
    stream.set_read_timeout(Some(PROXY_TEST_TIMEOUT)).ok();
    stream.set_write_timeout(Some(PROXY_TEST_TIMEOUT)).ok();
    match config.scheme {
        ProxyScheme::Http | ProxyScheme::Https => {
            // Minimal CONNECT probe; a 2xx/4xx response line proves the
            // proxy is listening and speaking HTTP.
            let probe = b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n";
            stream
                .write_all(probe)
                .map_err(|error| format!("could not talk to proxy {address}: {error}"))?;
            let mut first_line = [0u8; 128];
            let read = stream
                .read(&mut first_line)
                .map_err(|error| format!("proxy {address} did not answer: {error}"))?;
            let line = String::from_utf8_lossy(&first_line[..read]);
            if line.starts_with("HTTP/") {
                Ok(())
            } else {
                Err(format!(
                    "proxy {address} answered, but not as an HTTP proxy: {}",
                    line.trim()
                ))
            }
        }
        ProxyScheme::Socks5 => {
            // SOCKS5 greeting: version 5, one method, no authentication.
            stream
                .write_all(&[0x05, 0x01, 0x00])
                .map_err(|error| format!("could not talk to proxy {address}: {error}"))?;
            let mut reply = [0u8; 2];
            stream
                .read_exact(&mut reply)
                .map_err(|error| format!("proxy {address} did not answer: {error}"))?;
            if reply[0] == 0x05 && reply[1] == 0x00 {
                Ok(())
            } else {
                Err(format!(
                    "proxy {address} did not accept a SOCKS5 greeting (got {reply:?})"
                ))
            }
        }
    }
}

/// Run the connectivity test on a worker thread and return a
/// channel the caller can poll without blocking the UI. The UI
/// shows a spinner while waiting and reads the single result
/// when it arrives; the test itself is unchanged.
pub fn test_proxy_async(config: ProxyConfig) -> std::sync::mpsc::Receiver<Result<(), String>> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = test_proxy(&config);
        let _ = sender.send(result);
    });
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_parse_accepts_http_and_socks5_and_rejects_credentials() {
        assert_eq!(
            ProxyConfig::parse("http://127.0.0.1:8080")
                .unwrap()
                .display(),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            ProxyConfig::parse("socks5://proxy.example:1080")
                .unwrap()
                .scheme,
            ProxyScheme::Socks5
        );
        assert!(ProxyConfig::parse("http://user:pass@127.0.0.1:8080").is_err());
        assert!(ProxyConfig::parse("ftp://127.0.0.1:21").is_err());
        assert!(ProxyConfig::parse("127.0.0.1").is_err());
        assert!(ProxyConfig::parse("http://127.0.0.1:0").is_err());
        assert!(ProxyConfig::parse("http://127.0.0.1:99999").is_err());
    }

    #[test]
    fn proxy_test_fails_clearly_for_a_closed_port() {
        let config = ProxyConfig::parse("http://127.0.0.1:9").unwrap();
        let error = test_proxy(&config).unwrap_err();
        assert!(error.contains("could not connect"), "{error}");
    }

    #[test]
    fn proxy_test_async_returns_the_same_result_off_thread() {
        let config = ProxyConfig::parse("http://127.0.0.1:9").unwrap();
        let receiver = test_proxy_async(config);
        let error = receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("async proxy test answers")
            .unwrap_err();
        assert!(error.contains("could not connect"), "{error}");
    }
}
