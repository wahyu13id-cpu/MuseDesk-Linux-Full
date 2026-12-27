use thiserror::Error;
use url::Url;

#[derive(Debug, Error)]
pub enum WebUrlError {
    #[error("address is empty")]
    Empty,
    #[error("invalid web address: {0}")]
    Parse(#[from] url::ParseError),
    #[error("only HTTP and HTTPS addresses are allowed")]
    UnsupportedScheme,
    #[error("web address must include a host")]
    MissingHost,
    #[error("addresses containing embedded credentials are not allowed")]
    EmbeddedCredentials,
}

pub fn normalize_web_url(input: &str) -> Result<Url, WebUrlError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(WebUrlError::Empty);
    }

    let candidate = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let url = Url::parse(&candidate)?;

    if !matches!(url.scheme(), "http" | "https") {
        return Err(WebUrlError::UnsupportedScheme);
    }
    if url.host_str().is_none() {
        return Err(WebUrlError::MissingHost);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(WebUrlError::EmbeddedCredentials);
    }

    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_https_to_a_host() {
        assert_eq!(
            normalize_web_url("muse.ai").unwrap().as_str(),
            "https://muse.ai/"
        );
    }

    #[test]
    fn keeps_http_and_https_urls() {
        assert_eq!(
            normalize_web_url("http://example.com/chat")
                .unwrap()
                .as_str(),
            "http://example.com/chat"
        );
        assert_eq!(
            normalize_web_url("https://example.com").unwrap().as_str(),
            "https://example.com/"
        );
    }

    #[test]
    fn rejects_unsafe_schemes_and_embedded_credentials() {
        assert!(matches!(
            normalize_web_url("file:///etc/passwd"),
            Err(WebUrlError::UnsupportedScheme)
        ));
        assert!(matches!(
            normalize_web_url("javascript://example.com"),
            Err(WebUrlError::UnsupportedScheme)
        ));
        assert!(matches!(
            normalize_web_url("https://user:password@example.com"),
            Err(WebUrlError::EmbeddedCredentials)
        ));
    }

    #[test]
    fn rejects_empty_and_malformed_input() {
        assert!(matches!(normalize_web_url("  "), Err(WebUrlError::Empty)));
        assert!(normalize_web_url("https://bad host/").is_err());
    }
}
