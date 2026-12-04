// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Fetches release files over HTTPS, inside GitHub's hosts only.
//!
//! The release is found through `releases/latest/download/<asset>`, which
//! GitHub answers with a redirect to the tagged asset and then to its storage
//! host. Redirects are followed here, one hop at a time, because ureq offers no
//! hook to inspect a hop before it is requested: every `Location` is checked
//! against the allowlist first, and a refused one is never requested.

use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ureq::http::{Response, Uri};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body, Error as HttpError};

use crate::event::{Failure, Refusal};
use crate::manifest::MAX_MANIFEST_BYTES;

/// Where the latest release's assets are published.
pub const DEFAULT_BASE: &str = "https://github.com/arthjean/kori/releases/latest/download/";

/// The hosts a request may reach: GitHub itself, and the two hosts it has
/// served release assets from.
pub const ALLOWED_HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// Redirects followed in a row before giving up. GitHub uses two.
pub const MAX_REDIRECTS: usize = 5;

/// The time budget of a whole check, every request and redirect included.
pub const CHECK_BUDGET: Duration = Duration::from_secs(30);

/// The time budget of a whole download, manifest included. Not measured: a
/// 64 MiB artifact, the cap, arrives in it at about 75 kB/s, so only a link
/// too slow to be usable runs out, and a stalled one does not hold the run
/// lock for ever.
pub const DOWNLOAD_BUDGET: Duration = Duration::from_secs(15 * 60);

/// Points the feed at a loopback server, for tests and for trying a release
/// before it is published. Any other host is ignored with a warning: the
/// variable can redirect the updater to this machine, never elsewhere.
pub const FEED_VARIABLE: &str = "KORI_UPDATE_FEED_URL";

/// Where release files are fetched from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    /// The base every asset name is appended to, ending in `/`.
    base: String,
    /// The loopback origin a test feed lives at, also allowed as a redirect
    /// target so a fixture can redirect within itself.
    loopback: Option<Origin>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Origin {
    scheme: String,
    host: String,
    port: Option<u16>,
}

impl Origin {
    fn of(uri: &Uri) -> Option<Self> {
        Some(Self {
            scheme: uri.scheme_str()?.to_ascii_lowercase(),
            host: uri.host()?.to_ascii_lowercase(),
            port: uri.port_u16(),
        })
    }
}

/// What fetching one file produced, short of its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    /// The feed answered 404.
    NotFound,
    Failed(Failure),
    Refused(Refusal),
}

impl Feed {
    /// The feed the process environment selects.
    pub fn from_env(warnings: &mut dyn Write) -> Self {
        Self::select(std::env::var(FEED_VARIABLE).ok(), warnings)
    }

    fn select(value: Option<String>, warnings: &mut dyn Write) -> Self {
        let default = Self {
            base: DEFAULT_BASE.to_owned(),
            loopback: None,
        };
        let Some(value) = value.filter(|value| !value.is_empty()) else {
            return default;
        };
        let origin = value
            .parse::<Uri>()
            .ok()
            .and_then(|uri| Origin::of(&uri))
            .filter(|origin| {
                matches!(origin.scheme.as_str(), "http" | "https") && is_loopback(&origin.host)
            });
        match origin {
            Some(origin) if !value.contains('@') => {
                let mut base = value;
                if !base.ends_with('/') {
                    base.push('/');
                }
                Self {
                    base,
                    loopback: Some(origin),
                }
            }
            _ => {
                let _ = writeln!(
                    warnings,
                    "kori-update: ignoring {FEED_VARIABLE}={value}: only a loopback address is accepted"
                );
                default
            }
        }
    }

    /// The URL of one release asset.
    pub fn url(&self, asset: &str) -> String {
        format!("{}{asset}", self.base)
    }

    /// Whether a redirect may be followed to `uri`.
    fn allows(&self, uri: &Uri) -> bool {
        let Some(origin) = Origin::of(uri) else {
            return false;
        };
        // Credentials in a URL are never sent anywhere, even home.
        if uri.authority().is_some_and(|a| a.as_str().contains('@')) {
            return false;
        }
        if self.loopback.as_ref() == Some(&origin) {
            return true;
        }
        origin.scheme == "https"
            && matches!(origin.port, None | Some(443))
            && ALLOWED_HOSTS.contains(&origin.host.as_str())
    }
}

fn is_loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// An HTTP client bound to one deadline.
pub struct Client {
    agent: Agent,
    deadline: Instant,
}

impl Client {
    /// A client whose every request must finish before `budget` elapses.
    pub fn new(budget: Duration) -> Self {
        // rustls 0.23.48 deprecates the ring provider because it offers no
        // post-quantum key exchange; the provider that does is aws-lc-rs, whose
        // licences deny.toml has never been asked to allow. What the channel
        // protects is availability, not secrecy: every byte fetched is public
        // and is believed only once its minisign signature verifies, so a
        // recorded session decrypted years from now reveals nothing.
        #[allow(deprecated)]
        let crypto = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(crypto))
            .build();
        let agent: Agent = Agent::config_builder()
            .tls_config(tls)
            // Zero: every hop comes back here to be checked before it is taken.
            .max_redirects(0)
            .http_status_as_error(false)
            // The scheme is checked per hop by `Feed::allows`, which is what
            // lets a loopback fixture speak plain HTTP.
            .https_only(false)
            .user_agent(concat!("kori-update/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self {
            agent,
            deadline: Instant::now() + budget,
        }
    }

    /// Fetches one asset, following allowed redirects, capped at the manifest
    /// size.
    pub fn fetch(&self, feed: &Feed, asset: &str) -> Result<Vec<u8>, FetchError> {
        let mut response = self.open(feed, asset)?;
        response
            .body_mut()
            .with_config()
            .limit(MAX_MANIFEST_BYTES)
            .read_to_vec()
            .map_err(map_error)
    }

    /// Streams one asset into `sink`, chunk by chunk, together with the length
    /// the server announced. More than `cap` bytes, announced or received,
    /// stops the stream before the excess reaches `sink`.
    pub fn download(
        &self,
        feed: &Feed,
        asset: &str,
        cap: u64,
        sink: &mut Sink<'_>,
    ) -> Result<(), DownloadError> {
        let mut response = self.open(feed, asset).map_err(DownloadError::Fetch)?;
        let length = response.body().content_length();
        if length.is_some_and(|length| length > cap) {
            return Err(DownloadError::TooLarge);
        }
        let mut reader = response.body_mut().as_reader();
        let mut buffer = vec![0; 64 * 1024];
        let mut received: u64 = 0;
        loop {
            let read = match reader.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    let reason = if error.kind() == std::io::ErrorKind::TimedOut {
                        Failure::Timeout
                    } else {
                        Failure::Network
                    };
                    return Err(DownloadError::Fetch(FetchError::Failed(reason)));
                }
            };
            received += read as u64;
            if received > cap {
                return Err(DownloadError::TooLarge);
            }
            sink(&buffer[..read], length).map_err(DownloadError::Sink)?;
        }
    }

    /// Requests one asset and follows allowed redirects up to the response
    /// that carries it.
    fn open(&self, feed: &Feed, asset: &str) -> Result<Response<Body>, FetchError> {
        let mut url: Uri = feed
            .url(asset)
            .parse()
            .map_err(|_| FetchError::Failed(Failure::Network))?;
        for hop in 0..=MAX_REDIRECTS {
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(FetchError::Failed(Failure::Timeout));
            }
            let response = self
                .agent
                .get(&url)
                .config()
                .timeout_global(Some(remaining))
                .build()
                .call()
                .map_err(map_error)?;
            let status = response.status().as_u16();
            match status {
                200 => return Ok(response),
                404 => return Err(FetchError::NotFound),
                301 | 302 | 303 | 307 | 308 => {
                    if hop == MAX_REDIRECTS {
                        return Err(FetchError::Failed(Failure::TooManyRedirects));
                    }
                    let location = response
                        .headers()
                        .get("location")
                        .and_then(|value| value.to_str().ok())
                        .ok_or(FetchError::Failed(Failure::RedirectRefused))?;
                    let next = resolve(&url, location)
                        .ok_or(FetchError::Failed(Failure::RedirectRefused))?;
                    if !feed.allows(&next) {
                        return Err(FetchError::Failed(Failure::RedirectRefused));
                    }
                    url = next;
                }
                _ => return Err(FetchError::Failed(Failure::HttpStatus)),
            }
        }
        Err(FetchError::Failed(Failure::TooManyRedirects))
    }
}

/// Receives a download chunk by chunk, with the length the server announced.
pub type Sink<'a> = dyn FnMut(&[u8], Option<u64>) -> std::io::Result<()> + 'a;

/// Why a download stopped.
#[derive(Debug)]
pub enum DownloadError {
    Fetch(FetchError),
    /// More bytes than the cap.
    TooLarge,
    /// The sink refused a chunk, the disk being full for instance.
    Sink(std::io::Error),
}

/// A `Location` made absolute: as is when it names a scheme, against the
/// current origin when it is a path. Anything else is not followed.
fn resolve(current: &Uri, location: &str) -> Option<Uri> {
    let uri: Uri = location.parse().ok()?;
    if uri.scheme().is_some() && uri.authority().is_some() {
        return Some(uri);
    }
    if location.starts_with('/') && !location.starts_with("//") {
        let scheme = current.scheme_str()?;
        let authority = current.authority()?.as_str();
        return format!("{scheme}://{authority}{location}").parse().ok();
    }
    None
}

fn map_error(error: HttpError) -> FetchError {
    match error {
        HttpError::Timeout(_) => FetchError::Failed(Failure::Timeout),
        HttpError::BodyExceedsLimit(_) => FetchError::Refused(Refusal::TooLarge),
        _ => FetchError::Failed(Failure::Network),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed() -> Feed {
        Feed::select(None, &mut Vec::new())
    }

    #[test]
    fn the_default_feed_is_the_latest_release_on_github() {
        let feed = feed();
        assert_eq!(
            feed.url("SHA256SUMS.minisig"),
            "https://github.com/arthjean/kori/releases/latest/download/SHA256SUMS.minisig"
        );
        assert_eq!(
            feed.url("SHA256SUMS"),
            "https://github.com/arthjean/kori/releases/latest/download/SHA256SUMS"
        );
    }

    #[test]
    fn only_https_on_the_three_hosts_is_followed() {
        let feed = feed();
        let allowed = |url: &str| feed.allows(&url.parse().unwrap());
        assert!(allowed(
            "https://github.com/arthjean/kori/releases/download/v1/x"
        ));
        assert!(allowed(
            "https://release-assets.githubusercontent.com/x?sig=1"
        ));
        assert!(allowed("https://objects.githubusercontent.com:443/x"));
        assert!(allowed("https://GitHub.com/x"));
        assert!(!allowed("http://github.com/x"));
        assert!(!allowed("https://api.github.com/x"));
        assert!(!allowed("https://github.com.evil.example/x"));
        assert!(!allowed("https://user@github.com/x"));
        assert!(!allowed("https://user:pass@github.com/x"));
        assert!(!allowed("https://github.com:8443/x"));
        assert!(!allowed("https://127.0.0.1/x"));
    }

    #[test]
    fn the_feed_variable_accepts_loopback_only() {
        let mut warnings = Vec::new();
        let local = Feed::select(Some("http://127.0.0.1:8080".into()), &mut warnings);
        assert_eq!(local.url("SHA256SUMS"), "http://127.0.0.1:8080/SHA256SUMS");
        assert!(local.allows(&"http://127.0.0.1:8080/other".parse().unwrap()));
        assert!(!local.allows(&"http://127.0.0.1:9090/other".parse().unwrap()));
        assert!(
            Feed::select(Some("http://[::1]:1/".into()), &mut warnings)
                .loopback
                .is_some()
        );
        assert!(warnings.is_empty());

        for remote in [
            "https://evil.example",
            "http://10.0.0.1:80",
            "file:///tmp",
            "http://u@127.0.0.1:1",
        ] {
            let mut warnings = Vec::new();
            assert_eq!(Feed::select(Some(remote.into()), &mut warnings), feed());
            let warning = String::from_utf8(warnings).unwrap();
            assert!(warning.contains(FEED_VARIABLE), "{warning}");
        }
    }

    #[test]
    fn relative_locations_resolve_against_the_current_origin() {
        let current: Uri = "https://github.com/a/b".parse().unwrap();
        assert_eq!(
            resolve(&current, "/c/d").unwrap().to_string(),
            "https://github.com/c/d"
        );
        assert!(resolve(&current, "//evil.example/x").is_none());
        assert!(resolve(&current, "c/d").is_none());
    }
}
