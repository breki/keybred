//! GitHub release discovery and verified portable updates.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

mod install;
pub(crate) use install::StagedUpdate;
pub use install::{hold_release_lock, release_update_helper};
pub(crate) use install::{installation_can_update, last_failure};

const API: &str = "https://api.github.com/repos/breki/keybred/releases";
const PAGES: u8 = 10;
const RESPONSE_LIMIT: u64 = 4 * 1024 * 1024;
const ARCHIVE_LIMIT: u64 = 160 * 1024 * 1024;
const TARGET: Option<&str> = match option_env!("KEYBRED_PRODUCTION_BUILD") {
    Some(_) if cfg!(all(target_os = "linux", target_arch = "x86_64")) => {
        Some("linux-x86_64")
    }
    Some(_) if cfg!(all(target_os = "windows", target_arch = "x86_64")) => {
        Some("windows-x86_64")
    }
    _ => None,
};

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("GitHub request failed: {0}")]
    Http(#[from] Box<ureq::Error>),
    #[error("GitHub release metadata is invalid: {0}")]
    Metadata(#[from] serde_json::Error),
    #[error("Update archive could not be opened: {0}")]
    Archive(#[from] zip::result::ZipError),
    #[error("{0}")]
    Invalid(&'static str),
    #[error("Another Keybred window is still running")]
    InstallationBusy,
    #[error("Keybred changed while the update was pending")]
    InstallationChanged,
    #[error("Update recovery files are still in {stage:?}: {source}")]
    RecoveryRequired { stage: PathBuf, source: io::Error },
}

#[derive(Clone, Debug)]
pub(crate) struct Offer {
    pub(crate) version: Version,
    pub(crate) notes: String,
    pub(crate) asset: Option<Asset>,
}

impl Offer {
    pub(crate) fn page(&self) -> String {
        format!(
            "https://github.com/breki/keybred/releases/tag/v{}",
            self.version
        )
    }

    pub(crate) fn download(&self) -> Result<StagedUpdate, UpdateError> {
        self.download_into(&std::env::current_exe()?, |url| {
            Ok(get(&client(Duration::from_mins(3)), url)?
                .into_body()
                .into_reader())
        })
    }

    fn download_into<R: Read>(
        &self,
        current: &Path,
        fetch: impl FnOnce(&str) -> Result<R, UpdateError>,
    ) -> Result<StagedUpdate, UpdateError> {
        let asset = self.asset.as_ref().ok_or(UpdateError::Invalid(
            "No compatible download is available",
        ))?;
        let url = format!(
            "https://github.com/breki/keybred/releases/download/v{}/{}",
            self.version, asset.name
        );
        install::stage(verified_archive(fetch(&url)?, asset)?, current)
    }
}

fn verified_archive(
    body: impl Read,
    asset: &Asset,
) -> Result<File, UpdateError> {
    let mut archive = tempfile::tempfile()?;
    let bytes = io::copy(&mut body.take(asset.size + 1), &mut archive)?;
    if bytes != asset.size
        || archive_digest(&archive)?
            != asset.digest.as_deref().unwrap_or_default()
    {
        return Err(UpdateError::Invalid(
            "The download did not match GitHub’s size and checksum",
        ));
    }
    Ok(archive)
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

pub(crate) fn supported() -> bool {
    TARGET.is_some()
}

pub(crate) fn automatic_check_due(stamp: &Path, now: SystemTime) -> bool {
    let recent = fs::metadata(stamp)
        .and_then(|entry| entry.modified())
        .ok()
        .and_then(|modified| now.duration_since(modified).ok())
        .is_some_and(|age| age < Duration::from_hours(24));
    if recent {
        return false;
    }
    stamp
        .parent()
        .is_some_and(|parent| fs::create_dir_all(parent).is_ok())
        && fs::write(stamp, []).is_ok()
}

pub(crate) fn check() -> Result<Option<Offer>, UpdateError> {
    let Some(target) = TARGET else {
        return Ok(None);
    };
    let installed = Version::parse(crate::version())
        .map_err(|_| UpdateError::Invalid("Installed version is invalid"))?;
    let agent = client(Duration::from_secs(12));
    let releases = collect_releases(|page| {
        let url = format!("{API}?per_page=100&page={page}");
        let response = get(&agent, &url)?;
        read_releases(response.into_body().into_reader())
    })?;
    Ok(select(releases, &installed, target))
}

fn read_releases(body: impl Read) -> Result<Vec<Release>, UpdateError> {
    let mut bytes = Vec::new();
    body.take(RESPONSE_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > RESPONSE_LIMIT {
        return Err(UpdateError::Invalid(
            "GitHub returned too much release metadata",
        ));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn collect_releases(
    mut load: impl FnMut(u8) -> Result<Vec<Release>, UpdateError>,
) -> Result<Vec<Release>, UpdateError> {
    let mut releases = Vec::new();
    for page in 1..=PAGES {
        let entries = load(page)?;
        let last = entries.len() < 100;
        releases.extend(entries);
        if last {
            return Ok(releases);
        }
    }
    Err(UpdateError::Invalid(
        "GitHub returned too many release pages",
    ))
}

#[test]
fn download_must_match_size_and_digest_before_it_can_be_opened() {
    let data = b"abc";
    let asset = Asset {
        name: "test.zip".into(),
        size: 3,
        digest: Some("sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into()),
    };
    let mut archive = verified_archive(data.as_slice(), &asset).unwrap();
    let mut contents = Vec::new();
    archive.read_to_end(&mut contents).unwrap();
    assert_eq!(contents, data);
    for data in [b"ab".as_slice(), b"abcd", b"abd"] {
        assert!(verified_archive(data, &asset).is_err());
    }
}

#[test]
fn release_catalog_is_paginated_and_response_sizes_are_bounded() {
    let release = r#"{"tag_name":"v0.20.0","prerelease":false,"draft":false,"body":null,"assets":[]}"#;
    let full_page = format!("[{}]", [release; 100].join(","));
    let last_page = format!("[{release}]");
    let releases = collect_releases(|page| {
        read_releases(
            if page == 1 { &full_page } else { &last_page }.as_bytes(),
        )
    })
    .unwrap();
    assert_eq!(releases.len(), 101);
    assert!(collect_releases(|_| read_releases(full_page.as_bytes())).is_err());
    assert!(read_releases(io::repeat(b' ')).is_err());
    assert!(read_releases(b"invalid".as_slice()).is_err());
}

#[test]
fn startup_check_runs_at_most_once_a_day() {
    let dir = tempfile::tempdir().unwrap();
    let stamp = dir.path().join("config/last-check");
    assert!(automatic_check_due(&stamp, SystemTime::UNIX_EPOCH));
    let written = fs::metadata(&stamp).unwrap().modified().unwrap();
    let day = Duration::from_hours(24);
    assert!(!automatic_check_due(
        &stamp,
        written + day - Duration::from_secs(1)
    ));
    assert!(automatic_check_due(&stamp, written + day));
    assert!(!automatic_check_due(&stamp.join("bad"), written));
}

fn select(
    releases: Vec<Release>,
    installed: &Version,
    target: &str,
) -> Option<Offer> {
    let mut releases: Vec<_> = releases
        .into_iter()
        .filter_map(|release| {
            let version =
                Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
            (!release.prerelease
                && !release.draft
                && version.pre.is_empty()
                && version.build.is_empty()
                && &version > installed)
                .then_some((version, release))
        })
        .collect();
    releases.sort_by(|(left, _), (right, _)| right.cmp(left));
    let (version, latest) = releases.first()?;
    let name = format!("keybred-v{version}-{target}.zip");
    let asset = latest.assets.iter().find(|asset| {
        asset.name == name
            && (1..=ARCHIVE_LIMIT).contains(&asset.size)
            && asset
                .digest
                .as_deref()
                .and_then(|digest| digest.strip_prefix("sha256:"))
                .is_some_and(|hex| {
                    hex.len() == 64
                        && hex.bytes().all(|c| {
                            c.is_ascii_hexdigit() && !c.is_ascii_uppercase()
                        })
                })
    });
    let mut notes = Vec::with_capacity(releases.len());
    for (version, release) in &releases {
        let body = release
            .body
            .as_deref()
            .filter(|body| !body.trim().is_empty())
            .unwrap_or("Release notes are available on GitHub.");
        notes.push(format!("v{version}\n{body}"));
    }
    Some(Offer {
        version: version.clone(),
        notes: notes.join("\n\n"),
        asset: asset.cloned(),
    })
}

fn client(timeout: Duration) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .max_redirects(4)
        .timeout_global(Some(timeout))
        .build()
        .into()
}

fn get(
    agent: &ureq::Agent,
    url: &str,
) -> Result<ureq::http::Response<ureq::Body>, UpdateError> {
    agent
        .get(url)
        .header("User-Agent", concat!("Keybred/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|error| Box::new(error).into())
}

fn archive_digest(mut file: &File) -> io::Result<String> {
    use std::fmt::Write as _;
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(0))?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        digest.update(&buffer[..length]);
    }
    file.seek(SeekFrom::Start(0))?;
    let mut checksum = String::from("sha256:");
    for byte in digest.finalize() {
        let _ = write!(checksum, "{byte:02x}");
    }
    Ok(checksum)
}

#[test]
fn updater_requests_are_https_only() {
    let response = get(&client(Duration::from_secs(1)), "http://127.0.0.1:9");
    assert!(matches!(response, Err(UpdateError::Http(_))));
}

#[test]
fn download_uses_the_versioned_repository_asset() {
    use std::io::Write as _;
    let folder = tempfile::tempdir().unwrap();
    let name = if cfg!(windows) {
        "keybred.exe"
    } else {
        "keybred"
    };
    let current = folder.path().join(name);
    fs::write(folder.path().join(install::MARKER), install::MARKER_CONTENT)
        .unwrap();
    fs::write(&current, b"old").unwrap();
    let mut zip = zip::ZipWriter::new(tempfile::tempfile().unwrap());
    zip.start_file(
        name,
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored),
    )
    .unwrap();
    zip.write_all(b"new").unwrap();
    for notice in install::NOTICES {
        zip.start_file(
            notice,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(b"notice").unwrap();
    }
    let archive = zip.finish().unwrap();
    let mut offer = Offer {
        version: Version::new(0, 20, 0),
        notes: String::new(),
        asset: None,
    };
    assert_eq!(
        offer.page(),
        "https://github.com/breki/keybred/releases/tag/v0.20.0"
    );
    assert!(offer.download_into(&current, |_| Ok(io::empty())).is_err());
    offer.asset = Some(Asset {
        name: "keybred-v0.20.0-test.zip".into(),
        size: archive.metadata().unwrap().len(),
        digest: Some(archive_digest(&archive).unwrap()),
    });
    let stage = offer.download_into(&current, |url| {
        assert_eq!(url, "https://github.com/breki/keybred/releases/download/v0.20.0/keybred-v0.20.0-test.zip");
        Ok(archive)
    }).unwrap();
    assert_eq!(fs::read(current).unwrap(), b"old");
    drop(stage);
}

#[test]
fn offer_includes_intermediate_notes_and_requires_a_platform_digest() {
    let releases = r#"[
      {"tag_name":"v0.20.0","prerelease":false,"draft":false,"body":"Latest","assets":[{"name":"keybred-v0.20.0-linux-x86_64.zip","size":8,"digest":"sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}]},
      {"tag_name":"v0.21.0-rc.1","prerelease":true,"draft":false,"body":"Preview","assets":[]},
      {"tag_name":"v0.19.0","prerelease":false,"draft":false,"body":"Intermediate","assets":[]}
    ]"#;
    let installed = Version::new(0, 18, 0);
    let offer = |target| {
        select(serde_json::from_str(releases).unwrap(), &installed, target)
            .unwrap()
    };
    let linux = offer("linux-x86_64");
    assert_eq!(linux.version, Version::new(0, 20, 0));
    assert_eq!(linux.notes, "v0.20.0\nLatest\n\nv0.19.0\nIntermediate");
    assert!(linux.asset.is_some());
    assert!(offer("windows-x86_64").asset.is_none());
}
