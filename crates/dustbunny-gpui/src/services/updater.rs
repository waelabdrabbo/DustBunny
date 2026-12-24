//! Finding, checking and installing a newer release. The release list is not
//! signed, so nothing is installed before the package's own signature and the
//! version it was signed for are checked.

use super::{ApiError, ApiResult, Event, Services};
use base64::Engine as _;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt::Display;
use std::io::Read as _;
#[cfg(any(not(windows), test))]
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// Both overrides are read when compiling, for rehearsing an update against a
// local feed with a throwaway key; a finished app cannot be pointed elsewhere.
const RELEASES: &str = match option_env!("DUSTBUNNY_UPDATE_FEED") {
    Some(feed) => feed,
    None => "https://github.com/waelabdrabbo/DustBunny/releases/latest/download/latest.json",
};
const PUBLIC_KEY: &str = match option_env!("DUSTBUNNY_UPDATE_KEY") {
    Some(key) => key,
    None => {
        "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEVDOTA5NjVBMTg3OTdFM0MKUldROGZua1lXcGFRN0NCNzh0a004Ti94b0F5VFVIT0M0TXRXaitYYlpSdjhYUW1XK3UwaGNDa3gK"
    }
};
const REPORT_EVERY: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateProgress {
    pub version: String,
    pub downloaded: u64,
    pub total: Option<u64>,
}

#[derive(Deserialize)]
struct Release {
    version: String,
    notes: Option<String>,
    platforms: HashMap<String, Package>,
}

#[derive(Clone, Deserialize)]
struct Package {
    url: String,
    signature: String,
}

impl Release {
    fn version(&self) -> Result<Version, semver::Error> {
        Version::parse(self.version.trim_start_matches('v'))
    }

    fn package(&self, targets: &[String]) -> Option<Package> {
        let mut found = targets.iter().filter_map(|key| self.platforms.get(key));
        found.next().cloned()
    }
}

fn failed(what: &str) -> impl Fn(&dyn Display) -> ApiError + '_ {
    move |err| ApiError::from(format!("{what}: {err}"))
}

fn describe_request_error(
    what: &str,
    timeout: bool,
    connect: bool,
    status: Option<u16>,
    decode: bool,
) -> String {
    if timeout {
        format!("{what}. The request timed out — check your internet connection and try again.")
    } else if connect {
        format!("{what}. Could not reach GitHub — check your internet connection and try again.")
    } else if let Some(code) = status {
        match code {
            404 => format!("{what}. No published release manifest was found."),
            403 | 429 => {
                format!("{what}. GitHub rate-limited the request — try again in a few minutes.")
            }
            _ => format!("{what} (HTTP {code})."),
        }
    } else if decode {
        format!("{what}. The release information could not be read.")
    } else {
        format!("{what}. Check your internet connection and try again.")
    }
}

fn request_failed(what: &str, err: &reqwest::Error) -> ApiError {
    ApiError::from(describe_request_error(
        what,
        err.is_timeout(),
        err.is_connect(),
        err.status().map(|code| code.as_u16()),
        err.is_decode(),
    ))
}

fn client() -> ApiResult<reqwest::blocking::Client> {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    reqwest::blocking::Client::builder()
        .timeout(None)
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|err| request_failed("Could not check for updates", &err))
}

fn newer(client: &reqwest::blocking::Client) -> ApiResult<Option<Release>> {
    let failed = failed("Could not check for updates");
    let release: Release = client
        .get(RELEASES)
        .timeout(Duration::from_secs(60))
        .send()
        .and_then(|answer| answer.error_for_status())
        .and_then(|answer| answer.json())
        .map_err(|err| request_failed("Could not check for updates", &err))?;
    let version = release.version().map_err(|err| failed(&err))?;
    let current = Version::parse(env!("CARGO_PKG_VERSION")).map_err(|err| failed(&err))?;
    Ok((version > current).then_some(release))
}

pub fn check() -> ApiResult<Option<UpdateInfo>> {
    Ok(newer(&client()?)?.map(|release| UpdateInfo {
        version: release.version.trim_start_matches('v').to_owned(),
        notes: release.notes,
    }))
}

static INSTALLING: AtomicBool = AtomicBool::new(false);

struct InstallGuard;

impl Drop for InstallGuard {
    fn drop(&mut self) {
        INSTALLING.store(false, Ordering::SeqCst);
    }
}

pub fn install(app: &Services) -> ApiResult<()> {
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return Err("an update is already being downloaded".to_owned().into());
    }
    let _guard = InstallGuard;
    let failed = failed("Could not install the update");
    let client = client()?;
    let release = newer(&client)?
        .ok_or_else(|| ApiError::from("DustBunny is already up to date".to_owned()))?;
    let package = release
        .package(&platform::targets())
        .ok_or_else(|| failed(&"this release has no package for this system"))?;
    let mut answer = client
        .get(&package.url)
        .send()
        .and_then(|answer| answer.error_for_status())
        .map_err(|err| request_failed("Could not install the update", &err))?;
    let mut progress = UpdateProgress {
        version: release.version.trim_start_matches('v').to_owned(),
        downloaded: 0,
        total: answer.content_length(),
    };
    app.emit(Event::UpdateProgress(progress.clone()));
    let mut bytes = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    let mut reported = Instant::now();
    loop {
        let read = answer.read(&mut chunk).map_err(|err| failed(&err))?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
        progress.downloaded = bytes.len() as u64;
        if reported.elapsed() >= REPORT_EVERY || progress.total == Some(progress.downloaded) {
            reported = Instant::now();
            app.emit(Event::UpdateProgress(progress.clone()));
        }
    }
    verify(&bytes, &package.signature, PUBLIC_KEY, &release.version).map_err(|err| failed(&err))?;
    platform::install(app, &bytes).map_err(|err| failed(&err))
}

/// Whether the package was signed with our key, for the version announced.
fn verify(bytes: &[u8], signature: &str, key: &str, announced: &str) -> Result<(), String> {
    let decode = |text: &str| {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(text)
            .map_err(|err| err.to_string())?;
        String::from_utf8(bytes).map_err(|err| err.to_string())
    };
    let key = PublicKey::decode(&decode(key)?).map_err(|err| err.to_string())?;
    let signature = Signature::decode(&decode(signature)?).map_err(|err| err.to_string())?;
    key.verify(bytes, &signature, true)
        .map_err(|err| err.to_string())?;
    signed_for(signature.trusted_comment(), announced)
}

/// Signatures from before releases recorded their version carry none.
fn signed_for(comment: &str, announced: &str) -> Result<(), String> {
    let mut fields = comment.split('\t');
    let signed = fields.find_map(|field| field.strip_prefix("version:"));
    let plain = |version: &str| version.trim_start_matches('v').to_owned();
    match signed {
        Some(signed) if plain(signed) != plain(announced) => Err(format!(
            "the package is signed for version {signed}, not {announced}"
        )),
        _ => Ok(()),
    }
}

/// Puts `staged` where `target` is. What was there stays in `backup` until the
/// move succeeded and comes back when it did not.
#[cfg(any(target_os = "macos", test))]
fn replace(target: &Path, staged: &Path, backup: &Path) -> std::io::Result<()> {
    std::fs::rename(target, backup)?;
    if let Err(err) = std::fs::rename(staged, target) {
        std::fs::rename(backup, target)?;
        return Err(err);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{Path, Services, replace};
    use std::os::unix::fs::MetadataExt as _;
    use std::path::PathBuf;

    pub fn targets() -> Vec<String> {
        let system = format!("darwin-{}", std::env::consts::ARCH);
        vec![format!("{system}-app"), system]
    }

    fn bundle() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let bundle = exe.ancestors().nth(3)?;
        (bundle.extension()? == "app").then(|| bundle.to_path_buf())
    }

    pub fn install(_: &Services, bytes: &[u8]) -> Result<(), String> {
        let bundle = bundle().ok_or("DustBunny is not running from an app bundle")?;
        let text = |err: std::io::Error| err.to_string();
        let device = std::fs::symlink_metadata(&bundle).map_err(text)?.dev();
        let beside = bundle.parent().map(Path::to_path_buf);
        // The app is moved with renames, which stay within one volume.
        let root = [Some(std::env::temp_dir()), beside]
            .into_iter()
            .flatten()
            .find(|dir| dir.metadata().is_ok_and(|meta| meta.dev() == device))
            .ok_or("no writable folder on the app's volume")?;
        let work = tempfile::Builder::new()
            .prefix("dustbunny-update")
            .tempdir_in(root)
            .map_err(text)?;
        let unpacked = work.path().join("new");
        tar::Archive::new(flate2::read::GzDecoder::new(bytes))
            .unpack(&unpacked)
            .map_err(text)?;
        let staged = std::fs::read_dir(&unpacked)
            .map_err(text)?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|kind| kind == "app"))
            .ok_or("the package holds no app")?;
        let backup = work.path().join("previous.app");
        let moved = match replace(&bundle, &staged, &backup) {
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied && bundle.exists() => {
                replace_as_admin(&bundle, &staged, &backup)
            }
            other => other.map_err(text),
        };
        if !bundle.exists() {
            let kept = work.keep().join("previous.app");
            return Err(format!("the previous app is kept at {}", kept.display()));
        }
        moved?;
        let _ = dustbunny_core::process::command("touch")
            .arg(&bundle)
            .status();
        Ok(())
    }

    fn quoted(path: &Path) -> String {
        format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
    }

    fn replace_as_admin(target: &Path, staged: &Path, backup: &Path) -> Result<(), String> {
        let (target, staged, backup) = (quoted(target), quoted(staged), quoted(backup));
        let moves = format!(
            "mv -f {target} {backup} && {{ mv -f {staged} {target} || {{ mv -f {backup} {target}; exit 1; }}; }} && rm -rf {backup}"
        );
        let script = format!(
            "do shell script \"{}\" with administrator privileges",
            moves.replace('\\', r"\\").replace('"', "\\\"")
        );
        let output = dustbunny_core::process::command("/usr/bin/osascript")
            .arg("-e")
            .arg(script)
            .output()
            .map_err(|err| err.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::Services;

    pub fn targets() -> Vec<String> {
        let system = format!("windows-{}", std::env::consts::ARCH);
        vec![format!("{system}-nsis"), system]
    }

    /// Hands over to the installer, which replaces this app and opens the new
    /// one, so this never returns when it worked.
    pub fn install(app: &Services, bytes: &[u8]) -> Result<(), String> {
        const MSI: &[u8] = &[0xd0, 0xcf, 0x11, 0xe0];
        let kind = match bytes {
            bytes if bytes.starts_with(b"MZ") => "exe",
            bytes if bytes.starts_with(MSI) => "msi",
            _ => return Err("the package is not an installer".to_owned()),
        };
        let folder = tempfile::Builder::new()
            .prefix("dustbunny-update")
            .tempdir()
            .map_err(|err| err.to_string())?
            .keep();
        let installer = folder.join(format!("DustBunny-setup.{kind}"));
        std::fs::write(&installer, bytes).map_err(|err| err.to_string())?;
        let mut command = if kind == "exe" {
            let mut command = dustbunny_core::process::command(&installer);
            command.args(["/P", "/UPDATE", "/R"]);
            command
        } else {
            let mut command = dustbunny_core::process::command("msiexec.exe");
            command.arg("/i").arg(&installer);
            command.args(["/passive", "/promptrestart", "AUTOLAUNCHAPP=True"]);
            command
        };
        command.spawn().map_err(|err| err.to_string())?;
        super::super::mark_quitting();
        super::super::index::shutdown(app);
        std::process::exit(0);
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{Path, Services};

    enum Package {
        AppImage(std::path::PathBuf),
        Deb,
        Rpm,
    }

    fn package() -> Option<Package> {
        if let Some(image) = std::env::var_os("APPIMAGE") {
            return Some(Package::AppImage(image.into()));
        }
        let exe = std::env::current_exe().ok()?;
        if !exe.starts_with("/usr") {
            None
        } else if Path::new("/usr/bin/dpkg").exists() {
            Some(Package::Deb)
        } else if Path::new("/usr/bin/rpm").exists() {
            Some(Package::Rpm)
        } else {
            None
        }
    }

    pub fn targets() -> Vec<String> {
        let system = format!("linux-{}", std::env::consts::ARCH);
        match package() {
            Some(Package::Deb) => vec![format!("{system}-deb")],
            Some(Package::Rpm) => vec![format!("{system}-rpm")],
            _ => vec![format!("{system}-appimage"), system],
        }
    }

    pub fn install(_: &Services, bytes: &[u8]) -> Result<(), String> {
        let text = |err: std::io::Error| err.to_string();
        let (magic, tool, kind): (&[u8], _, _) = match package() {
            Some(Package::AppImage(image)) => {
                if !bytes.starts_with(b"\x7fELF") {
                    return Err("the package is not an AppImage".to_owned());
                }
                let folder = image.parent().ok_or("the AppImage has no folder")?;
                let mut next = tempfile::NamedTempFile::new_in(folder).map_err(text)?;
                std::io::Write::write_all(&mut next, bytes).map_err(text)?;
                next.as_file().sync_all().map_err(text)?;
                let permissions = image.metadata().map_err(text)?.permissions();
                std::fs::set_permissions(next.path(), permissions).map_err(text)?;
                return next
                    .persist(&image)
                    .map(|_| ())
                    .map_err(|err| text(err.error));
            }
            Some(Package::Deb) => (b"!<arch>", ["dpkg", "-i"], "deb"),
            Some(Package::Rpm) => (b"\xed\xab\xee\xdb", ["rpm", "-U"], "rpm"),
            None => return Err("this copy was not installed from a package".to_owned()),
        };
        if !bytes.starts_with(magic) {
            return Err(format!("the package is not a {kind}"));
        }
        let folder = tempfile::tempdir().map_err(text)?;
        let file = folder.path().join(format!("dustbunny.{kind}"));
        std::fs::write(&file, bytes).map_err(text)?;
        let status = dustbunny_core::process::command("pkexec")
            .args(tool)
            .arg(&file)
            .status()
            .map_err(text)?;
        if status.success() {
            Ok(())
        } else {
            Err("the package manager refused the package".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_is_read_and_matched_to_the_system() {
        let release: Release = serde_json::from_str(
            r#"{"version":"v9.1.0","notes":"New","platforms":{
                "darwin-aarch64":{"url":"https://example.test/a","signature":"s"}}}"#,
        )
        .unwrap();
        assert_eq!(release.version().unwrap(), Version::new(9, 1, 0));
        let targets = |names: [&str; 2]| names.map(str::to_owned);
        let found = release.package(&targets(["darwin-aarch64-app", "darwin-aarch64"]));
        assert_eq!(found.unwrap().url, "https://example.test/a");
        assert!(
            release
                .package(&targets(["linux-x86_64", "none"]))
                .is_none()
        );
    }

    #[test]
    fn a_package_signed_for_another_version_is_refused() {
        assert!(signed_for("timestamp:1\tfile:a\tversion:1.2.3", "v1.2.3").is_ok());
        assert!(signed_for("timestamp:1\tfile:a", "1.2.3").is_ok());
        assert!(signed_for("timestamp:1\tversion:1.0.0", "1.2.3").is_err());
    }

    /// The key and signature are minisign's own published example.
    #[test]
    fn only_the_signed_bytes_pass() {
        let encode = |text: &str| base64::engine::general_purpose::STANDARD.encode(text);
        let key = encode(
            "untrusted comment: minisign public key E7620F1842B4E81F\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3",
        );
        let signature = encode(
            "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1556193335\tfile:test\ny/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==",
        );
        assert!(verify(b"test", &signature, &key, "1.0.0").is_ok());
        assert!(verify(b"tampered", &signature, &key, "1.0.0").is_err());
        assert!(verify(b"test", &signature, PUBLIC_KEY, "1.0.0").is_err());
    }

    #[test]
    fn a_failed_move_leaves_the_app_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        std::fs::create_dir(at("app")).unwrap();
        std::fs::write(at("app/version"), "old").unwrap();
        assert!(replace(&at("app"), &at("missing"), &at("backup")).is_err());
        assert_eq!(std::fs::read(at("app/version")).unwrap(), b"old");
        std::fs::create_dir(at("new")).unwrap();
        std::fs::write(at("new/version"), "new").unwrap();
        replace(&at("app"), &at("new"), &at("backup")).unwrap();
        assert_eq!(std::fs::read(at("app/version")).unwrap(), b"new");
        assert_eq!(std::fs::read(at("backup/version")).unwrap(), b"old");
    }

    #[test]
    fn request_errors_are_human_readable_without_raw_urls() {
        let check = "Could not check for updates";
        assert!(describe_request_error(check, true, false, None, false).contains("timed out"));
        assert!(describe_request_error(check, false, true, None, false).contains("reach GitHub"));
        assert!(
            describe_request_error(check, false, false, Some(404), false)
                .contains("release manifest")
        );
        assert!(
            describe_request_error(check, false, false, Some(429), false).contains("rate-limited")
        );
        assert!(describe_request_error(check, false, false, Some(503), false).contains("HTTP 503"));
        assert!(
            describe_request_error(check, false, false, None, true).contains("could not be read")
        );
    }
}
