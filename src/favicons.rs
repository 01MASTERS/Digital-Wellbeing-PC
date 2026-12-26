//! Website logos that Chromium browsers have already saved. Their files are only read, and nothing is downloaded.
// shortcut: Firefox stores its icons differently; add it when someone who uses Firefox misses them.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Result};

use crate::catalog;
use crate::store::log;

/// How many pages use a picture, and the picture as a PNG.
type Logo = (u32, Vec<u8>);

/// Logos by domain, for those of `sites` that any browser has one for.
pub fn find(sites: &HashSet<String>) -> HashMap<String, Logo> {
    let mut best: HashMap<String, Logo> = HashMap::new();
    for file in databases() {
        match read(&file, sites) {
            Ok(found) => {
                for (site, logo) in found {
                    if best.get(&site).is_none_or(|known| logo.0 > known.0) {
                        best.insert(site, logo);
                    }
                }
            }
            Err(error) => log(&format!("reading website logos from {}: {error}", file.display())),
        }
    }
    best
}

/// One for each profile of each browser.
fn databases() -> Vec<PathBuf> {
    [
        ("LOCALAPPDATA", r"Google\Chrome\User Data"),
        ("LOCALAPPDATA", r"Microsoft\Edge\User Data"),
        ("LOCALAPPDATA", r"BraveSoftware\Brave-Browser\User Data"),
        ("LOCALAPPDATA", r"Vivaldi\User Data"),
        ("APPDATA", "Opera Software"),
    ]
    .into_iter()
    .filter_map(|(base, folder)| std::fs::read_dir(Path::new(&std::env::var_os(base)?).join(folder)).ok())
    .flatten()
    .flatten()
    .map(|profile| profile.path().join("Favicons"))
    .filter(|file| file.is_file())
    .collect()
}

fn read(file: &Path, sites: &HashSet<String>) -> Result<HashMap<String, Logo>> {
    // A running browser keeps its file locked. `immutable` reads it without asking for the lock.
    let path = file.to_string_lossy().replace('%', "%25").replace('?', "%3f").replace('#', "%23").replace('\\', "/");
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(format!("file:///{path}?immutable=1"), flags)?;

    let mut uses: HashMap<(String, i64), u32> = HashMap::new();
    let mut pages = db.prepare("SELECT page_url, icon_id FROM icon_mapping")?;
    let mut rows = pages.query([])?;
    while let Some(row) = rows.next()? {
        if let Some(site) = catalog::normalize_domain(&row.get::<_, String>(0)?).filter(|site| sites.contains(site)) {
            *uses.entry((site, row.get(1)?)).or_default() += 1;
        }
    }
    // Some pages have their own icon, so take the one most of the site's pages share.
    let mut ranked: Vec<_> = uses.into_iter().collect();
    ranked.sort_by_key(|((_, icon), uses)| (Reverse(*uses), *icon));
    let mut pictures = db.prepare(
        "SELECT image_data FROM favicon_bitmaps WHERE icon_id=?1 AND LENGTH(image_data) > 0 ORDER BY width DESC LIMIT 1",
    )?;
    let mut found = HashMap::new();
    for ((site, icon), uses) in ranked {
        if !found.contains_key(&site)
            && let Some(picture) = pictures.query_row([icon], |r| r.get(0)).optional()?
        {
            found.insert(site, (uses, picture));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sharpest_picture_of_the_most_used_icon_is_read_while_the_browser_has_its_file_locked() {
        let folder = std::env::temp_dir().join(format!("wellbeing 100% #{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Favicons");
        let browser = Connection::open(&file).unwrap();
        browser
            .execute_batch(
                "CREATE TABLE icon_mapping(id INTEGER PRIMARY KEY, page_url TEXT, icon_id INTEGER);
                 CREATE TABLE favicon_bitmaps(id INTEGER PRIMARY KEY, icon_id INTEGER, image_data BLOB, width INTEGER);
                 INSERT INTO icon_mapping(page_url, icon_id) VALUES
                     ('https://www.example.com/', 1), ('https://example.com/a?b=c', 1), ('https://example.com/odd', 2),
                     ('https://private.test/', 2), ('https://empty.example.org/', 3);
                 INSERT INTO favicon_bitmaps(icon_id, image_data, width) VALUES
                     (1, x'10', 16), (1, x'20', 32), (2, x'30', 32), (3, x'', 0);
                 PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE;",
            )
            .unwrap();
        let wanted = ["example.com", "empty.example.org", "never.example.net"].map(String::from).into();
        let found = read(&file, &wanted);
        drop(browser);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found.unwrap(), HashMap::from([("example.com".into(), (2, vec![0x20]))]));
    }
}
