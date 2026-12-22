//! Newer versions, from the releases on GitHub. Asked for once a day unless that is turned off,
//! with nothing about who asks.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::*;

type Outcome<T> = std::result::Result<T, String>;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "ouwou/whip";
pub const SETUP: &str = "whip-setup.exe";
const MOST: usize = 64 << 20;
const BAD: &str = "GitHub's answer about the latest version makes no sense";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    /// Below github.com.
    path: String,
    sha256: String,
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

impl Release {
    fn read(answer: &[u8]) -> Outcome<Self> {
        let answer: Answer = serde_json::from_slice(answer).map_err(|_| BAD)?;
        numbers(&answer.tag_name).ok_or(BAD)?;
        let setup = answer.assets.into_iter().find(|a| a.name == SETUP).ok_or(BAD)?;
        // Nothing is taken from anywhere else.
        let path = setup.browser_download_url.strip_prefix("https://github.com").unwrap_or_default().to_string();
        let sha256 = setup.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).unwrap_or_default().to_lowercase();
        let ours = path.starts_with(&format!("/{REPO}/releases/download/")) && !path.contains("..");
        if !ours || sha256.len() != 64 {
            return Err(BAD.into());
        }
        Ok(Self {
            version: answer.tag_name.trim_start_matches('v').into(),
            notes: answer.body.unwrap_or_default().replace('\r', ""),
            path,
            sha256,
        })
    }

    /// What is new, in a few lines.
    pub fn summary(&self, most: usize) -> Vec<String> {
        let lines = self.notes.lines().map(|l| l.trim().trim_start_matches(['-', '*', '#', ' ']).replace('`', ""));
        lines.filter(|l| !l.is_empty() && !l.contains("Full Changelog")).take(most).collect()
    }
}

/// For tests: a folder with `latest.json` and the setup instead of GitHub.
fn instead() -> Option<PathBuf> {
    std::env::var_os("WHIP_RELEASES").filter(|_| cfg!(debug_assertions)).map(PathBuf::from)
}

/// The latest release, if it is newer than this program.
pub fn check() -> Outcome<Option<Release>> {
    let answer = match instead() {
        Some(folder) => fs::read(folder.join("latest.json")).map_err(|e| e.to_string())?,
        None => match get("api.github.com", &format!("/repos/{REPO}/releases/latest"), 4 << 20) {
            // Not there, or only for those who may see it.
            Err(Failed::Answer(404)) => {
                let out = gh(&["api", &format!("repos/{REPO}/releases/latest")])?;
                if out.is_empty() {
                    return Ok(None);
                }
                out
            }
            answer => answer.map_err(|e| e.to_string())?,
        },
    };
    let release = Release::read(&answer)?;
    Ok((numbers(&release.version) > numbers(CURRENT)).then_some(release))
}

/// The tool of GitHub, for those who are signed in there. Whip itself never sees their token.
fn gh(args: &[&str]) -> Outcome<Vec<u8>> {
    let out = Command::new("gh").args(args).creation_flags(CREATE_NO_WINDOW.0).output();
    match out {
        Ok(o) if o.status.success() => Ok(o.stdout),
        Ok(o) if String::from_utf8_lossy(&o.stderr).contains("404") => Ok(vec![]),
        _ => Err("The releases of whip cannot be seen from this computer".into()),
    }
}

/// A checked setup, which nobody can change for as long as this is there.
pub struct Installer {
    path: PathBuf,
    pub version: String,
    _locked: File,
}

fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"whip\update")
}

/// What an update before left.
pub fn clean() {
    let _ = fs::remove_dir_all(folder());
}

pub fn download(release: &Release) -> Outcome<Installer> {
    let text = |e: io::Error| e.to_string();
    let path = folder().join(SETUP);
    fs::create_dir_all(folder()).map_err(text)?;
    match instead() {
        Some(from) => {
            fs::copy(from.join(SETUP), &path).map_err(text)?;
        }
        None => match get("github.com", &release.path, MOST) {
            Ok(bytes) => File::create(&path).and_then(|mut f| f.write_all(&bytes)).map_err(text)?,
            Err(Failed::Answer(404)) => {
                let (tag, to) = (format!("v{}", release.version), path.to_string_lossy());
                gh(&["release", "download", &tag, "-R", REPO, "-p", SETUP, "-O", &to, "--clobber"])?;
            }
            Err(e) => return Err(e.to_string()),
        },
    }
    // Checked as it is on disk, and from here on nobody can write to it or replace it.
    let mut locked = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(&path).map_err(text)?;
    let mut written = Vec::new();
    locked.read_to_end(&mut written).map_err(text)?;
    if sha256(&written) != release.sha256 {
        drop(locked);
        let _ = fs::remove_file(&path);
        return Err("The download is damaged, or not what was released".into());
    }
    Ok(Installer { path, version: release.version.clone(), _locked: locked })
}

impl Installer {
    /// It ends this whip, takes its place and starts the new one.
    pub fn run(&self) -> io::Result<()> {
        Command::new(&self.path).arg("--install").spawn().map(|_| ())
    }
}

fn sha256(bytes: &[u8]) -> String {
    let mut out = [0u8; 32];
    let _ = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut out) };
    out.iter().map(|b| format!("{b:02x}")).collect()
}

// ---- the network

enum Failed {
    Answer(u32),
    Network(Error),
    TooMuch,
}

impl From<Error> for Failed {
    fn from(e: Error) -> Self {
        Self::Network(e)
    }
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Answer(403 | 429) => write!(f, "GitHub wants fewer questions. Try again in an hour"),
            Self::Answer(n) => write!(f, "GitHub answered with error {n}"),
            Self::Network(e) => write!(f, "GitHub cannot be reached ({})", e.code().0 & 0xffff),
            Self::TooMuch => write!(f, "GitHub sent more than expected"),
        }
    }
}

/// Closes itself.
struct Internet(*mut std::ffi::c_void);

impl Internet {
    fn new(handle: *mut std::ffi::c_void) -> Result<Self> {
        if handle.is_null() { Err(Error::from_thread()) } else { Ok(Self(handle)) }
    }
}

impl Drop for Internet {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Over HTTPS only, wherever it is redirected to.
fn get(host: &str, path: &str, most: usize) -> std::result::Result<Vec<u8>, Failed> {
    unsafe {
        let proxy = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Internet::new(WinHttpOpen(w!("whip"), proxy, None, None, 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 15_000)?;
        let connection = Internet::new(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0))?;
        let path = HSTRING::from(path);
        let secure = WINHTTP_FLAG_SECURE;
        let request =
            Internet::new(WinHttpOpenRequest(connection.0, w!("GET"), &path, None, None, std::ptr::null(), secure))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
        let (mut status, mut size) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let to = Some((&raw mut status).cast());
        WinHttpQueryHeaders(request.0, what, None, to, &mut size, std::ptr::null_mut())?;
        if status != 200 {
            return Err(Failed::Answer(status));
        }
        let mut out = Vec::new();
        let mut part = vec![0u8; 64 << 10];
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut read)?;
            if read == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&part[..read as usize]);
            if out.len() > most {
                return Err(Failed::TooMuch);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_releases() {
        let hash = sha256(b"abc");
        assert_eq!(hash, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let answer = |version: &str, url: &str, digest: &str| {
            let assets =
                serde_json::json!([{"name": "x"}, {"name": SETUP, "browser_download_url": url, "digest": digest}]);
            Release::read(serde_json::json!({"tag_name": version, "body": "- One `x`\r\n\r\n**Full Changelog**: y", "assets": assets}).to_string().as_bytes())
        };
        let (url, digest) =
            (format!("https://github.com/{REPO}/releases/download/v1.2.3/{SETUP}"), format!("sha256:{hash}"));
        let r = answer("v1.2.3", &url, &digest).unwrap();
        assert_eq!((&*r.version, &*r.sha256, r.summary(5)), ("1.2.3", &*hash, vec!["One x".to_string()]));
        for (version, url, digest) in [
            ("latest", &*url, &*digest),
            ("v1.2.3", &*url.replace("https", "http"), &digest),
            ("v1.2.3", &url.replace(".com", ".com.example"), &digest),
            ("v1.2.3", &url.replace("ouwou", "someone"), &digest),
            ("v1.2.3", &url.replace("v1.2.3", "../../x"), &digest),
            ("v1.2.3", &url, "sha256:12"),
        ] {
            assert!(answer(version, url, digest).is_err(), "{version} {url} {digest}");
        }
        assert!(Release::read(b"<html>").is_err());
        assert!(numbers("v0.10.0") > numbers("0.9.9") && numbers("1.2").is_none() && numbers(CURRENT).is_some());
    }

    #[test]
    #[ignore = "asks GitHub"]
    fn asks_github() {
        println!("latest: {:?}", check());
        println!(
            "{:?}",
            get("api.github.com", "/repos/ouwou/issai/releases/latest", 4 << 20)
                .map(|a| a.len())
                .map_err(|e| e.to_string())
        );
        println!("{:?}", get("whip.invalid", "/", 9).map(|a| a.len()).map_err(|e| e.to_string()));
    }
}
