use crate::{App, Store};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt,
    fs::File,
    io::{Read, Write},
    time::Duration,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    NotFound,
    RateLimited,
    Offline,
    ServerError(u16),
    HttpStatus(u16),
}
impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "No published release was found on GitHub."),
            Self::RateLimited => {
                write!(f, "GitHub rate limit reached. Wait a while and try again.")
            }
            Self::Offline => write!(
                f,
                "Couldn't reach GitHub. Check your internet connection and try again."
            ),
            Self::ServerError(code) => {
                write!(
                    f,
                    "GitHub returned a server error (HTTP {code}). Try again later."
                )
            }
            Self::HttpStatus(code) => write!(f, "GitHub request failed (HTTP {code})."),
        }
    }
}
impl std::error::Error for FetchError {}
impl FetchError {
    /// True when further GitHub requests in the same check batch are bound to fail too.
    pub fn should_stop_batch(&self) -> bool {
        matches!(self, Self::Offline | Self::RateLimited)
    }
}

pub(crate) enum Response {
    NotModified,
    Ok {
        etag: Option<String>,
        body: ureq::Body,
    },
}

#[derive(Deserialize)]
struct GitRelease {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    assets: Vec<Asset>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub digest: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub package: Asset,
    pub extra: Option<Asset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
}
impl Release {
    pub fn size(&self, extra: bool) -> u64 {
        self.package.size
            + if extra {
                self.extra.as_ref().map_or(0, |x| x.size)
            } else {
                0
            }
    }
}
pub type Cache = BTreeMap<String, Release>;
pub(crate) fn host(address: &str) -> String {
    #[cfg(feature = "fixture")]
    if let Ok(server) = std::env::var("TOOLBOX_HOST") {
        return server;
    }
    format!("https://{address}")
}

/// Reads an HTTP response body, classifying interrupted transfers as `FetchError::Offline`.
pub(crate) fn read_body(mut body: ureq::Body) -> Result<Vec<u8>> {
    body.read_to_vec().map_err(|_| FetchError::Offline.into())
}

pub(crate) fn get_conditional(url: &str, secs: u64, etag: Option<&str>) -> Result<Response> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(secs)))
        .timeout_connect(Some(Duration::from_secs(12)))
        .http_status_as_error(false)
        .build();
    let agent: ureq::Agent = config.into();
    let mut req = agent.get(url).header("User-Agent", "gabi-toolbox");
    if let Some(tag) = etag {
        req = req.header("If-None-Match", tag);
    }
    let resp = match req.call() {
        Ok(resp) => resp,
        Err(ureq::Error::BadUri(e)) => anyhow::bail!("Invalid URL: {e}"),
        Err(ureq::Error::Http(e)) => anyhow::bail!("Invalid HTTP request: {e}"),
        Err(_) => return Err(FetchError::Offline.into()),
    };
    let status = resp.status().as_u16();
    match status {
        304 => Ok(Response::NotModified),
        200..=299 => {
            let etag = resp
                .headers()
                .get("etag")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            Ok(Response::Ok {
                etag,
                body: resp.into_body(),
            })
        }
        404 => Err(FetchError::NotFound.into()),
        429 => Err(FetchError::RateLimited.into()),
        403 => {
            let mut rate_limited = resp
                .headers()
                .get("x-ratelimit-remaining")
                .and_then(|v| v.to_str().ok())
                == Some("0")
                || resp.headers().contains_key("retry-after");
            if !rate_limited {
                let mut snippet = String::new();
                let _ = resp
                    .into_body()
                    .into_reader()
                    .take(4096)
                    .read_to_string(&mut snippet);
                let lower = snippet.to_ascii_lowercase();
                rate_limited = lower.contains("rate limit")
                    || lower.contains("secondary rate")
                    || lower.contains("abuse detection");
            }
            if rate_limited {
                Err(FetchError::RateLimited.into())
            } else {
                Err(FetchError::HttpStatus(403).into())
            }
        }
        500..=599 => Err(FetchError::ServerError(status).into()),
        code => Err(FetchError::HttpStatus(code).into()),
    }
}

pub(crate) fn get(url: &str, secs: u64) -> Result<ureq::Body> {
    match get_conditional(url, secs, None)? {
        Response::Ok { body, .. } => Ok(body),
        Response::NotModified => Err(FetchError::HttpStatus(304).into()),
    }
}

fn select(a: &App, r: GitRelease) -> Result<Release> {
    ensure!(
        !r.draft && !r.prerelease,
        "Release {} is not a stable release",
        r.tag_name
    );
    let version = r
        .tag_name
        .strip_prefix('v')
        .context("Expected release tag vX.Y.Z")?
        .to_owned();
    let parsed = semver::Version::parse(&version)?;
    ensure!(
        parsed.pre.is_empty(),
        "Release {} is a pre-release",
        r.tag_name
    );
    let find = |pattern: &str| -> Result<Asset> {
        let name = a.asset_name(pattern, &version)?;
        let mut list = r.assets.iter().filter(|x| x.name == name);
        let asset = list
            .next()
            .with_context(|| format!("Release has no {name}"))?;
        ensure!(list.next().is_none(), "Ambiguous release asset");
        Ok(asset.clone())
    };
    let package = find(&a.asset)?;
    let extra = a.optional.as_ref().map(|s| find(&s.asset)).transpose()?;
    Ok(Release {
        version,
        package,
        extra,
        etag: None,
    })
}

/// Validates that a cached or user-approved `Release` is stable, matches `app`'s current
/// platform assets, and carries SHA-256 digests.
pub(crate) fn validate_approved(app: &App, rel: &Release, require_extra: bool) -> Result<()> {
    let parsed = semver::Version::parse(&rel.version)?;
    ensure!(
        parsed.pre.is_empty(),
        "Pre-release versions are not supported"
    );
    let expected_pkg = app.asset_name(&app.asset, &rel.version)?;
    ensure!(
        rel.package.name == expected_pkg,
        "Package asset does not match target"
    );
    ensure!(
        rel.package
            .digest
            .as_deref()
            .is_some_and(|d| d.starts_with("sha256:")),
        "Missing package digest"
    );
    if require_extra {
        let opt = app.optional.as_ref().context("No optional component")?;
        let ext = rel.extra.as_ref().context("Missing optional asset")?;
        let expected_ext = app.asset_name(&opt.asset, &rel.version)?;
        ensure!(
            ext.name == expected_ext,
            "Optional asset does not match target"
        );
        ensure!(
            ext.digest
                .as_deref()
                .is_some_and(|d| d.starts_with("sha256:")),
            "Missing optional asset digest"
        );
    } else if let (Some(opt), Some(ext)) = (&app.optional, &rel.extra) {
        let expected_ext = app.asset_name(&opt.asset, &rel.version)?;
        ensure!(
            ext.name == expected_ext,
            "Optional asset does not match target"
        );
    }
    Ok(())
}

impl Store {
    pub fn cache(&self) -> Result<Cache> {
        self.load("releases.json")
    }
    pub fn check(&self, a: &App) -> Result<Release> {
        a.target().context("Unsupported target")?;
        let cached = self
            .cache()?
            .remove(&a.id)
            .filter(|r| validate_approved(a, r, a.optional.is_some()).is_ok());
        let etag = cached.as_ref().and_then(|r| r.etag.as_deref());
        let url = format!(
            "{}/repos/vgabi94/{}/releases/latest",
            host("api.github.com"),
            a.repo
        );
        match get_conditional(&url, 25, etag)? {
            Response::NotModified => cached.context("GitHub returned 304 without cached release"),
            Response::Ok { etag, body } => {
                let bytes = read_body(body)?;
                let mut release = select(a, serde_json::from_slice(&bytes)?)?;
                release.etag = etag;
                let _guard = self.lock("cache.lock")?;
                let mut cache = self.cache()?;
                cache.insert(a.id.clone(), release.clone());
                self.write("releases.json", &cache)?;
                Ok(release)
            }
        }
    }
}
pub type Progress<'a> = dyn FnMut(u64, u64) -> Result<()> + 'a;
pub(crate) fn download(
    app: &App,
    release: &Release,
    asset: &Asset,
    out: &mut File,
    mut offset: u64,
    total: u64,
    progress: &mut Progress<'_>,
) -> Result<()> {
    let url = format!(
        "{}/vgabi94/{}/releases/download/v{}/{}",
        host("github.com"),
        app.repo,
        release.version,
        asset.name
    );
    let digest = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .context("Missing SHA-256 digest on GitHub")?;
    ensure!(asset.size <= 1024 * 1024 * 1024, "Package too large");
    let mut src = match get(&url, 600) {
        Ok(body) => body.into_reader(),
        Err(e) if matches!(e.downcast_ref(), Some(FetchError::NotFound)) => {
            anyhow::bail!(
                "Release file {} was not found on GitHub. Check for updates and try again.",
                asset.name
            );
        }
        Err(e) => return Err(e),
    };
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    let end = offset + asset.size;
    loop {
        let n = src.read(&mut buf).context("Download interrupted")?;
        if n == 0 {
            break;
        }
        offset += n as u64;
        ensure!(offset <= end, "Unexpected package size");
        out.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
        progress(offset, total)?;
    }
    ensure!(
        offset == end && format!("{:x}", hash.finalize()) == digest,
        "Incomplete or corrupt download: {}",
        asset.name
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
    };

    #[test]
    fn prereleases_and_drafts_are_rejected() {
        let app = crate::catalog::bundled().unwrap().remove(0).app;
        let asset_name = app.asset_name(&app.asset, "1.0.0-rc.1").unwrap();
        let make = |tag: &str, pre: bool, draft: bool| GitRelease {
            tag_name: tag.into(),
            prerelease: pre,
            draft,
            assets: vec![Asset {
                name: asset_name.clone(),
                size: 10,
                digest: Some("sha256:abc".into()),
            }],
        };
        assert!(select(&app, make("v1.0.0-rc.1", false, false)).is_err());
        assert!(select(&app, make("v1.0.0", true, false)).is_err());
        assert!(select(&app, make("v1.0.0", false, true)).is_err());
    }

    #[test]
    fn approved_release_validation_checks_version_assets_and_digests() {
        let app = crate::catalog::bundled().unwrap().remove(0).app;
        let name = app.asset_name(&app.asset, "1.0.0").unwrap();
        let good = Release {
            version: "1.0.0".into(),
            package: Asset {
                name,
                size: 10,
                digest: Some("sha256:deadbeef".into()),
            },
            extra: None,
            etag: None,
        };
        assert!(validate_approved(&app, &good, false).is_ok());

        let mut pre = good.clone();
        pre.version = "1.0.0-rc.1".into();
        assert!(validate_approved(&app, &pre, false).is_err());

        let mut wrong_asset = good.clone();
        wrong_asset.package.name = "wrong.zip".into();
        assert!(validate_approved(&app, &wrong_asset, false).is_err());

        let mut no_digest = good;
        no_digest.package.digest = None;
        assert!(validate_approved(&app, &no_digest, false).is_err());
    }

    #[test]
    fn conditional_get_sends_etag_and_handles_304_and_rate_limits() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let handle = thread::spawn(move || {
            for stream in listener.incoming().take(4) {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                reader.read_line(&mut req_line).unwrap();
                let mut if_none_match = None;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = trimmed.split_once(':')
                        && k.eq_ignore_ascii_case("if-none-match")
                    {
                        if_none_match = Some(v.trim().to_owned());
                    }
                }
                let n = hits_srv.fetch_add(1, Ordering::SeqCst);
                let reply = if req_line.contains("/secondary") {
                    let body = r#"{"message":"You have exceeded a secondary rate limit."}"#;
                    format!(
                        "HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                } else if req_line.contains("/ratelimit") {
                    "HTTP/1.1 403 Forbidden\r\nX-RateLimit-Remaining: 0\r\nContent-Length: 0\r\n\r\n"
                        .to_owned()
                } else if n == 0 {
                    assert!(if_none_match.is_none());
                    "HTTP/1.1 200 OK\r\nETag: \"abc123\"\r\nContent-Length: 2\r\n\r\n{}".to_owned()
                } else {
                    assert_eq!(if_none_match.as_deref(), Some("\"abc123\""));
                    "HTTP/1.1 304 Not Modified\r\n\r\n".to_owned()
                };
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        let base = format!("http://{addr}");
        let r1 = get_conditional(&format!("{base}/ok"), 5, None).unwrap();
        let etag = match r1 {
            Response::Ok { etag, .. } => etag,
            Response::NotModified => panic!("expected 200"),
        };
        assert_eq!(etag.as_deref(), Some("\"abc123\""));

        let r2 = get_conditional(&format!("{base}/ok"), 5, etag.as_deref()).unwrap();
        assert!(matches!(r2, Response::NotModified));

        let err = get_conditional(&format!("{base}/ratelimit"), 5, None)
            .err()
            .unwrap();
        assert_eq!(
            err.downcast_ref::<FetchError>(),
            Some(&FetchError::RateLimited)
        );

        let err2 = get_conditional(&format!("{base}/secondary"), 5, None)
            .err()
            .unwrap();
        assert_eq!(
            err2.downcast_ref::<FetchError>(),
            Some(&FetchError::RateLimited)
        );
        handle.join().unwrap();
    }
}
