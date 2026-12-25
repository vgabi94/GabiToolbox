use crate::{App, Store};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    time::Duration,
};

#[derive(Deserialize)]
struct GitRelease {
    tag_name: String,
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
pub(crate) fn get(url: &str, secs: u64) -> Result<ureq::Body> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(secs)))
        .timeout_connect(Some(Duration::from_secs(12)))
        .build();
    let agent: ureq::Agent = config.into();
    Ok(agent
        .get(url)
        .header("User-Agent", "gabi-toolbox")
        .call()
        .context("GitHub request failed")?
        .into_body())
}
fn select(a: &App, r: GitRelease) -> Result<Release> {
    let version = r
        .tag_name
        .strip_prefix('v')
        .context("Expected release tag vX.Y.Z")?
        .to_owned();
    semver::Version::parse(&version)?;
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
    })
}
impl Store {
    pub fn cache(&self) -> Result<Cache> {
        self.load("releases.json")
    }
    pub fn check(&self, a: &App) -> Result<Release> {
        a.target().context("Unsupported target")?;
        let mut body = get(
            &format!(
                "{}/repos/vgabi94/{}/releases/latest",
                host("api.github.com"),
                a.repo
            ),
            25,
        )?;
        let release = select(a, serde_json::from_slice(&body.read_to_vec()?)?)?;
        let _guard = self.lock("cache.lock")?;
        let mut cache = self.cache()?;
        cache.insert(a.id.clone(), release.clone());
        self.write("releases.json", &cache)?;
        Ok(release)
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
    let mut src = get(&url, 600)?.into_reader();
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
