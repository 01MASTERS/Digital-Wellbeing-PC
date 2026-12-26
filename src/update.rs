//! Updates from this project's releases on GitHub. The only part of the app that goes online, and only when asked.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
use windows::core::HSTRING;

use crate::store::log;
use crate::win;

const LATEST: &str = "https://api.github.com/repos/01MASTERS/Digital-Wellbeing-PC/releases/latest";
const DOWNLOADS: &str = "https://github.com/01MASTERS/Digital-Wellbeing-PC/releases/download/";
const FILE: &str = "DigitalWellbeing.exe";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
}

/// How far an update has got, for Settings to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Update {
    #[default]
    NotChecked,
    Checking,
    Latest,
    Available(Release),
    Downloading(Release),
    Failed(&'static str),
}

/// Asks GitHub whether there is a newer version.
pub fn check() -> Update {
    let answer = std::env::temp_dir().join(format!("wellbeing-release-{}.json", std::process::id()));
    let release = download(LATEST, &answer).and_then(|json| newest(&json, DOWNLOADS));
    let _ = std::fs::remove_file(&answer);
    match release {
        Ok(release) if is_newer(&release.version, env!("CARGO_PKG_VERSION")) => Update::Available(release),
        Ok(_) => Update::Latest,
        Err(error) => failed(&*error, "Couldn't reach GitHub. Check your connection and try again"),
    }
}

/// Puts `release` in this program's place and starts it. Returns only if something went wrong or this is closing.
pub fn install(release: &Release) -> Update {
    let replace = || -> Result<()> {
        let program = std::env::current_exe()?;
        let new = program.with_extension("new");
        let fetched = fetch(release, &new).and_then(|()| Ok(swap(&program, &new)?));
        let _ = std::fs::remove_file(&new); // still there only after a failure
        fetched?;
        win::spawn_self("--updated")?;
        win::close(win::tracker_window());
        win::close(win::dashboard_window());
        Ok(())
    };
    match replace() {
        Ok(()) => Update::Downloading(release.clone()),
        Err(error) => failed(&*error, "The update didn't work, so you still have the old version. Try again"),
    }
}

/// Runs first in the new version: waits for the old one to close, then deletes it.
pub fn finish() {
    let wait = |seconds, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() && start.elapsed() < Duration::from_secs(seconds) {
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    wait(10, &|| win::tracker_window().is_none() && win::dashboard_window().is_none());
    // The lock goes just after the window. The Python version has no such window and keeps its lock.
    wait(3, &|| !win::is_tracker_running());
    if let Ok(program) = std::env::current_exe() {
        let old = old_copy(&program);
        wait(3, &|| std::fs::remove_file(&old).is_ok() || !old.exists());
    }
}

fn failed(error: &dyn std::error::Error, message: &'static str) -> Update {
    log(&format!("updating: {error}"));
    Update::Failed(message)
}

fn download(url: &str, file: &Path) -> Result<Vec<u8>> {
    unsafe { URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(file), 0, None)? };
    Ok(std::fs::read(file)?)
}

fn fetch(release: &Release, file: &Path) -> Result<()> {
    let program = download(&release.url, file)?;
    if sha256(&program)? != release.sha256 { Err("the download does not match its checksum".into()) } else { Ok(()) }
}

/// Reads GitHub's description of a release. Its program has to come from `downloads` and have a checksum.
fn newest(json: &[u8], downloads: &str) -> Result<Release> {
    let json: serde_json::Value = serde_json::from_slice(json)?;
    let program = json["assets"].as_array().and_then(|files| files.iter().find(|file| file["name"] == FILE));
    let program = program.ok_or("the release has no program")?;
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    let url = text(&program["browser_download_url"]);
    if !url.starts_with(downloads) {
        return Err(format!("the release points to {url}").into());
    }
    let digest = text(&program["digest"]);
    let sha256 = digest.strip_prefix("sha256:").ok_or("the release has no checksum")?.to_owned();
    Ok(Release { version: text(&json["tag_name"]).trim_start_matches('v').to_owned(), url, sha256 })
}

fn is_newer(version: &str, than: &str) -> bool {
    let numbers = |version: &str| version.split('.').map(str::parse).collect::<std::result::Result<Vec<u32>, _>>().ok();
    numbers(version) > numbers(than)
}

fn sha256(bytes: &[u8]) -> Result<String> {
    let mut hash = [0; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash) }.ok()?;
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn old_copy(program: &Path) -> PathBuf {
    program.with_extension("old.exe")
}

/// Windows lets a running program be renamed, but not overwritten.
fn swap(program: &Path, new: &Path) -> std::io::Result<()> {
    let old = old_copy(program);
    std::fs::rename(program, &old)?;
    std::fs::rename(new, program).inspect_err(|_| {
        if let Err(error) = std::fs::rename(&old, program) {
            log(&format!("the program is now called {}: {error}", old.display()));
        }
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        for (version, than, newer) in [
            ("2.0.1", "2.0.0", true),
            ("2.10.0", "2.9.9", true),
            ("3.0.0", "2.9.9", true),
            ("2.0.0", "2.0.0", false),
            ("1.9.0", "2.0.0", false),
            ("next", "2.0.0", false),
            ("", "2.0.0", false),
        ] {
            assert_eq!(is_newer(version, than), newer, "{version} and {than}");
        }
    }

    /// Answers one request for each of `answers`, in order.
    fn serve(answers: Vec<Vec<u8>>) -> String {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for answer in answers {
                let (mut client, _) = server.accept().unwrap();
                let _ = client.read(&mut [0; 4096]);
                write!(client, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len()).unwrap();
                client.write_all(&answer).unwrap();
            }
        });
        address
    }

    #[test]
    fn only_an_intact_program_from_the_right_place_replaces_the_old_one() {
        let folder = std::env::temp_dir().join(format!("wellbeing update {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (program, new) = (folder.join("App.exe"), folder.join("App.new"));
        std::fs::write(&program, "old").unwrap();
        // The checksum of "abc", from the standard that defines SHA-256.
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let site = serve(vec![b"abc".to_vec(), b"abd".to_vec()]);
        let release = |url: &str, digest: &str| {
            serde_json::json!({"tag_name": "v2.1.0", "assets": [
                {"name": "notes.txt"},
                {"name": FILE, "browser_download_url": url, "digest": digest},
            ]})
            .to_string()
            .into_bytes()
        };
        let good = newest(&release(&format!("{site}app"), &format!("sha256:{abc}")), &site).unwrap();
        assert_eq!((good.version.as_str(), good.sha256.as_str()), ("2.1.0", abc));
        assert!(newest(&release("https://example.com/app", &format!("sha256:{abc}")), &site).is_err());
        assert!(newest(&release(&format!("{site}app"), ""), &site).is_err());
        assert!(newest(b"{}", &site).is_err() && newest(b"<html>", &site).is_err());

        fetch(&good, &new).unwrap();
        swap(&program, &new).unwrap();
        let read = |file: &Path| std::fs::read_to_string(file).unwrap();
        assert_eq!((read(&program), read(&old_copy(&program)), new.exists()), ("abc".into(), "old".into(), false));

        // One wrong byte, and then a file that is not there: the program stays as it is.
        let damaged = Release { url: format!("{site}damaged"), ..good };
        assert!(fetch(&damaged, &new).unwrap_err().to_string().contains("checksum"));
        std::fs::remove_file(&new).unwrap();
        assert!(swap(&program, &new).is_err());
        assert_eq!(read(&program), "abc");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
