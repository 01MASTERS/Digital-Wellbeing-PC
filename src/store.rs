//! SQLite storage. The tables match the original Python version, so its history carries over.

use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate};
use rusqlite::{Connection, OptionalExtension, Result, Row, Transaction, TransactionBehavior, named_params, params};

use crate::catalog;
use crate::model::{Category, Kind, Rule, Settings, Time, split_by_hour};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS usage (
    day TEXT NOT NULL, hour INTEGER NOT NULL, app_id TEXT NOT NULL, app_name TEXT NOT NULL,
    seconds REAL NOT NULL DEFAULT 0, opens INTEGER NOT NULL DEFAULT 0,
    focus_seconds REAL NOT NULL DEFAULT 0, bedtime_seconds REAL NOT NULL DEFAULT 0,
    PRIMARY KEY (day, hour, app_id));
CREATE TABLE IF NOT EXISTS site_usage (
    day TEXT NOT NULL, hour INTEGER NOT NULL, domain TEXT NOT NULL,
    seconds REAL NOT NULL DEFAULT 0, opens INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, hour, domain));
CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, day TEXT NOT NULL,
    kind TEXT NOT NULL, app_id TEXT, detail TEXT);
CREATE INDEX IF NOT EXISTS events_day_kind ON events(day, kind);
CREATE TABLE IF NOT EXISTS rules (
    app_id TEXT PRIMARY KEY, app_name TEXT NOT NULL, daily_limit_minutes INTEGER,
    focus_block INTEGER NOT NULL DEFAULT 0, bedtime_block INTEGER NOT NULL DEFAULT 0,
    category TEXT NOT NULL DEFAULT 'Other');
CREATE TABLE IF NOT EXISTS site_rules (
    domain TEXT PRIMARY KEY, display_name TEXT NOT NULL, daily_limit_minutes INTEGER,
    focus_block INTEGER NOT NULL DEFAULT 0, bedtime_block INTEGER NOT NULL DEFAULT 0,
    category TEXT NOT NULL DEFAULT 'Social');
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS apps (app_id TEXT PRIMARY KEY, name TEXT NOT NULL, source TEXT NOT NULL);
";

/// Time on one app or website within one hour.
pub struct Cell {
    pub day: NaiveDate,
    pub hour: usize,
    pub kind: Kind,
    pub id: String,
    pub seconds: f64,
    pub opens: u32,
}

/// An app or website that has been used or has a rule.
pub struct Known {
    pub rule: Rule,
    /// Where its icon comes from. Empty if it was looked for and not found.
    pub source: Option<String>,
}

#[derive(Default, Clone, Copy)]
pub struct DayFacts {
    pub sessions: u32,
    pub blocked: u32,
    pub focus_seconds: f64,
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Totals {
    pub days: u32,
    pub apps: u32,
    pub sites: u32,
}

pub struct Store {
    db: Connection,
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("WELLBEING_DATA_DIR").map_or_else(
        || PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("DigitalWellbeing"),
        PathBuf::from,
    )
}

/// Appends to wellbeing.log, starting over once it passes 1 MB.
pub fn log(message: &str) {
    let path = data_dir().join("wellbeing.log");
    let full = path.metadata().is_ok_and(|m| m.len() > 1_000_000);
    let file = std::fs::OpenOptions::new().create(true).write(true).append(!full).truncate(full).open(path);
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{} {message}", Local::now().format("%F %T"));
    }
}

/// (table, id column, name column)
fn rule_table(kind: Kind) -> (&'static str, &'static str, &'static str) {
    match kind {
        Kind::App => ("rules", "app_id", "app_name"),
        Kind::Site => ("site_rules", "domain", "display_name"),
    }
}

fn rule_from_row(kind: Kind, row: &Row) -> Result<Rule> {
    Ok(Rule {
        kind,
        id: row.get(0)?,
        name: row.get(1)?,
        limit_minutes: row.get(2)?,
        focus_block: row.get(3)?,
        bedtime_block: row.get(4)?,
        category: Category::parse(&row.get::<_, String>(5)?),
    })
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder); // opening the database reports any real problem
        }
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        // With WAL this can lose the last seconds in a power cut but never corrupts, and avoids a disk flush per sample.
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.execute_batch(SCHEMA)?;
        Ok(Self { db })
    }

    pub fn settings(&self) -> Result<Settings> {
        let mut statement = self.db.prepare_cached("SELECT key, value FROM settings")?;
        let rows = statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut values = serde_json::Map::new();
        for row in rows {
            let (key, value) = row?;
            values.insert(key, serde_json::from_str(&value).map_err(json_error)?);
        }
        serde_json::from_value(values.into()).map_err(json_error)
    }

    /// Changes settings starting from what is stored now, since the tracker and the window both write them.
    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings> {
        // Rolls back if anything below fails.
        let transaction = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let mut settings = self.settings()?;
        change(&mut settings);
        if let serde_json::Value::Object(values) = serde_json::to_value(&settings).map_err(json_error)? {
            for (key, value) in values {
                transaction.execute(
                    "INSERT INTO settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value=?2",
                    params![key, value.to_string()],
                )?;
            }
        }
        transaction.commit()?;
        Ok(settings)
    }

    pub fn add_app_time(&self, id: &str, name: &str, span: (Time, Time), focus: bool, bedtime: bool) -> Result<()> {
        for (day, hour, seconds) in split_by_hour(span.0, span.1, &Local) {
            self.add_usage(&day, hour, id, name, seconds, 0, focus, bedtime)?;
        }
        Ok(())
    }

    pub fn add_app_open(&self, id: &str, name: &str, at: Time) -> Result<()> {
        let local = at.with_timezone(&Local);
        let hour = chrono::Timelike::hour(&local);
        self.add_usage(&local.date_naive().to_string(), hour, id, name, 0.0, 1, false, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn add_usage(&self, day: &str, hour: u32, id: &str, name: &str, seconds: f64, opens: u32, focus: bool, bedtime: bool) -> Result<()> {
        self.db
            .prepare_cached(
                "INSERT INTO usage(day, hour, app_id, app_name, seconds, opens, focus_seconds, bedtime_seconds)
                 VALUES (:day, :hour, :id, :name, :seconds, :opens, :seconds * :focus, :seconds * :bedtime)
                 ON CONFLICT(day, hour, app_id) DO UPDATE SET app_name=:name, seconds=seconds + :seconds,
                 opens=opens + :opens, focus_seconds=focus_seconds + :seconds * :focus,
                 bedtime_seconds=bedtime_seconds + :seconds * :bedtime",
            )?
            .execute(named_params! {
                ":day": day, ":hour": hour, ":id": id, ":name": name, ":seconds": seconds,
                ":opens": opens, ":focus": focus, ":bedtime": bedtime,
            })?;
        Ok(())
    }

    pub fn add_site_time(&self, domain: &str, span: (Time, Time), mut opened: bool) -> Result<()> {
        for (day, hour, seconds) in split_by_hour(span.0, span.1, &Local) {
            self.db
                .prepare_cached(
                    "INSERT INTO site_usage(day, hour, domain, seconds, opens) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(day, hour, domain) DO UPDATE SET seconds=seconds + ?4, opens=opens + ?5",
                )?
                .execute(params![day, hour, domain, seconds, opened])?;
            opened = false;
        }
        Ok(())
    }

    pub fn add_event(&self, kind: &str, at: Time, id: Option<&str>, detail: Option<&str>) -> Result<()> {
        let day = at.with_timezone(&Local).date_naive().to_string();
        self.db.execute(
            "INSERT INTO events(at, day, kind, app_id, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![at.to_rfc3339(), day, kind, id, detail],
        )?;
        Ok(())
    }

    /// Remembers what an app is called and where its icon is. What is already known stays while its icon still exists.
    pub fn save_app(&self, id: &str, name: &str, source: &str) -> Result<()> {
        let known = self.db.query_row("SELECT source FROM apps WHERE app_id=?1", [id], |r| r.get::<_, String>(0));
        if known.optional()?.is_some_and(|s| s.starts_with("shell:") || Path::new(&s).is_file()) {
            return Ok(());
        }
        self.db.execute(
            "INSERT INTO apps(app_id, name, source) VALUES (?1, ?2, ?3)
             ON CONFLICT(app_id) DO UPDATE SET name=?2, source=?3",
            params![id, name, source],
        )?;
        Ok(())
    }

    pub fn seconds_on(&self, kind: Kind, id: &str, day: NaiveDate) -> Result<f64> {
        let sql = match kind {
            Kind::App => "SELECT TOTAL(seconds) FROM usage WHERE day=?1 AND app_id=?2",
            Kind::Site => "SELECT TOTAL(seconds) FROM site_usage WHERE day=?1 AND domain=?2",
        };
        self.db.prepare_cached(sql)?.query_row(params![day.to_string(), id], |r| r.get(0))
    }

    pub fn rule(&self, kind: Kind, id: &str) -> Result<Option<Rule>> {
        let (table, id_column, _) = rule_table(kind);
        self.db
            .prepare_cached(&format!("SELECT * FROM {table} WHERE {id_column}=?1"))?
            .query_row([id], |r| rule_from_row(kind, r))
            .optional()
    }

    pub fn save_rule(&self, rule: &Rule) -> Result<()> {
        let (table, id, name) = rule_table(rule.kind);
        self.db.execute(
            &format!(
                "INSERT INTO {table}({id}, {name}, daily_limit_minutes, focus_block, bedtime_block, category)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT({id}) DO UPDATE SET
                 daily_limit_minutes=?3, focus_block=?4, bedtime_block=?5, category=?6"
            ),
            params![rule.id, rule.name, rule.limit_minutes, rule.focus_block, rule.bedtime_block, rule.category.name()],
        )?;
        Ok(())
    }

    /// Everything that was used or has a rule, most used first.
    pub fn known(&self) -> Result<Vec<Known>> {
        let mut known = Vec::new();
        for kind in [Kind::App, Kind::Site] {
            let sql = match kind {
                Kind::App => {
                    "SELECT id, COALESCE(a.name, MAX(u.app_name), MAX(r.app_name)), r.daily_limit_minutes,
                     IFNULL(r.focus_block, 0), IFNULL(r.bedtime_block, 0), r.category, a.source
                     FROM (SELECT app_id AS id FROM usage UNION SELECT app_id FROM rules)
                     LEFT JOIN usage u ON u.app_id=id LEFT JOIN rules r ON r.app_id=id LEFT JOIN apps a ON a.app_id=id
                     GROUP BY id ORDER BY TOTAL(u.seconds) DESC, id"
                }
                Kind::Site => {
                    "SELECT id, id, r.daily_limit_minutes,
                     IFNULL(r.focus_block, 0), IFNULL(r.bedtime_block, 0), r.category, a.source
                     FROM (SELECT domain AS id FROM site_usage UNION SELECT domain FROM site_rules)
                     LEFT JOIN site_usage u ON u.domain=id LEFT JOIN site_rules r ON r.domain=id
                     LEFT JOIN apps a ON a.app_id=id
                     GROUP BY id ORDER BY TOTAL(u.seconds) DESC, id"
                }
            };
            let mut statement = self.db.prepare_cached(sql)?;
            let rows = statement.query_map([], |r| {
                let id: String = r.get(0)?;
                let category: Option<String> = r.get(5)?;
                let recorded: String = r.get(1)?;
                Ok(Known {
                    source: r.get(6)?,
                    rule: Rule {
                        kind,
                        name: catalog::app_name(&id).map_or(recorded, str::to_owned),
                        limit_minutes: r.get(2)?,
                        focus_block: r.get(3)?,
                        bedtime_block: r.get(4)?,
                        category: category.map_or_else(|| catalog::default_category(kind, &id), |c| Category::parse(&c)),
                        id,
                    },
                })
            })?;
            for row in rows {
                let row = row?;
                if is_countable(kind, &row.rule.id) {
                    known.push(row);
                }
            }
        }
        Ok(known)
    }

    pub fn cells(&self, from: NaiveDate, to: NaiveDate) -> Result<Vec<Cell>> {
        let mut cells = Vec::new();
        for (kind, sql) in [
            (Kind::App, "SELECT day, hour, app_id, seconds, opens FROM usage WHERE day BETWEEN ?1 AND ?2"),
            (Kind::Site, "SELECT day, hour, domain, seconds, opens FROM site_usage WHERE day BETWEEN ?1 AND ?2"),
        ] {
            let mut statement = self.db.prepare_cached(sql)?;
            let rows = statement.query_map(params![from.to_string(), to.to_string()], |r| {
                Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            for row in rows {
                let (day, hour, id, seconds, opens): (String, u8, String, f64, u32) = row?;
                if let (Ok(day), true) = (day.parse(), hour < 24 && is_countable(kind, &id)) {
                    cells.push(Cell { day, hour: hour.into(), kind, id, seconds, opens });
                }
            }
        }
        Ok(cells)
    }

    pub fn facts(&self, from: NaiveDate, to: NaiveDate) -> Result<DayFacts> {
        let days = params![from.to_string(), to.to_string()];
        let mut facts = DayFacts {
            focus_seconds: self.db.query_row(
                "SELECT TOTAL(focus_seconds) FROM usage WHERE day BETWEEN ?1 AND ?2",
                days,
                |r| r.get(0),
            )?,
            ..DayFacts::default()
        };
        (facts.sessions, facts.blocked) = self.db.query_row(
            "SELECT COUNT(*) FILTER (WHERE kind='session_start'), COUNT(*) FILTER (WHERE kind='blocked')
             FROM events WHERE day BETWEEN ?1 AND ?2",
            days,
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(facts)
    }

    pub fn totals(&self) -> Result<Totals> {
        self.db.query_row(
            "SELECT COUNT(DISTINCT day), COUNT(DISTINCT app_id), (SELECT COUNT(DISTINCT domain) FROM site_usage) FROM usage",
            [],
            |r| Ok(Totals { days: r.get(0)?, apps: r.get(1)?, sites: r.get(2)? }),
        )
    }

    /// Deletes recorded activity from `since` on, or all of it. Limits, schedules and settings stay.
    /// Deleting all of it includes the logos of visited websites.
    pub fn clear_history(&self, since: Option<NaiveDate>) -> Result<()> {
        let everything = since.is_none();
        let since = since.map_or_else(String::new, |d| d.to_string());
        let transaction = self.db.unchecked_transaction()?;
        for table in ["usage", "site_usage", "events"] {
            transaction.execute(&format!("DELETE FROM {table} WHERE day >= ?1"), [&since])?;
        }
        if everything {
            transaction.execute("DELETE FROM apps WHERE app_id NOT LIKE '%.exe'", [])?;
            let icons = self.db.path().and_then(|path| Path::new(path).parent()).map(|folder| folder.join("icons"));
            for icon in icons.and_then(|folder| folder.read_dir().ok()).into_iter().flatten().flatten() {
                if icon.file_name().to_string_lossy().starts_with("site_") {
                    std::fs::remove_file(icon.path()).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
                }
            }
        }
        transaction.commit()
    }

    pub fn export_csv(&self) -> Result<String> {
        let mut csv = String::from("\u{feff}day,hour,app_id,app_name,seconds,opens,focus_seconds,bedtime_seconds\r\n");
        let mut statement = self.db.prepare(
            "SELECT day, hour, app_id, app_name, seconds, opens, focus_seconds, bedtime_seconds
             FROM usage ORDER BY day, hour, app_id",
        )?;
        let mut rows = statement.query([])?;
        while let Some(r) = rows.next()? {
            let quote = |text: String| format!("\"{}\"", text.replace('"', "\"\""));
            csv += &format!(
                "{},{},{},{},{:.1},{},{:.1},{:.1}\r\n",
                r.get::<_, String>(0)?,
                r.get::<_, u32>(1)?,
                quote(r.get(2)?),
                quote(r.get(3)?),
                r.get::<_, f64>(4)?,
                r.get::<_, u32>(5)?,
                r.get::<_, f64>(6)?,
                r.get::<_, f64>(7)?,
            );
        }
        Ok(csv)
    }
}

/// Older versions counted the lock screen as an app and PDF names as websites.
fn is_countable(kind: Kind, id: &str) -> bool {
    match kind {
        Kind::App => !catalog::is_lock_screen(id),
        Kind::Site => catalog::normalize_domain(id).is_some(),
    }
}

fn json_error(error: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(error.into())
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::model::Mode;

    fn store() -> Store {
        Store::open(Path::new(":memory:")).unwrap()
    }

    fn rule(kind: Kind, id: &str) -> Rule {
        Rule {
            kind,
            id: id.into(),
            name: id.into(),
            limit_minutes: Some(45),
            focus_block: true,
            bedtime_block: false,
            category: Category::Games,
        }
    }

    #[test]
    fn rules_and_settings_survive_clearing_history() {
        let store = store();
        let now = chrono::Utc::now();
        let today = now.with_timezone(&Local).date_naive();
        let minute = |days: i64| {
            let end = now - Duration::days(days);
            (end - Duration::seconds(1), end)
        };
        for days in [0, 10] {
            store.add_app_time("editor.exe", "Editor", minute(days), true, false).unwrap();
            store.add_site_time("example.com", minute(days), true).unwrap();
        }
        store.add_event("blocked", now, Some("editor.exe"), None).unwrap();
        for kind in [Kind::App, Kind::Site] {
            store.save_rule(&rule(kind, if kind == Kind::App { "game.exe" } else { "example.com" })).unwrap();
        }
        store.update(|s| s.start(Mode::Focus, Some(25), now)).unwrap();
        assert_eq!(store.totals().unwrap().apps, 1);
        assert_eq!(store.facts(today, today).unwrap().blocked, 1);

        store.clear_history(Some(today)).unwrap();
        assert_eq!(store.cells(today - chrono::Days::new(1), today).unwrap().len(), 0);
        assert!(!store.cells(today - chrono::Days::new(11), today).unwrap().is_empty());
        store.clear_history(None).unwrap();
        assert_eq!(store.totals().unwrap(), Totals::default());
        assert_eq!(store.rule(Kind::App, "game.exe").unwrap(), Some(rule(Kind::App, "game.exe")));
        assert_eq!(store.rule(Kind::Site, "example.com").unwrap(), Some(rule(Kind::Site, "example.com")));
        assert!(store.settings().unwrap().is_on(Mode::Focus, now));
    }

    #[test]
    fn clearing_everything_forgets_which_websites_were_visited() {
        let folder = std::env::temp_dir().join(format!("wellbeing clear {}", std::process::id()));
        std::fs::create_dir_all(folder.join("icons")).unwrap();
        let store = Store::open(&folder.join("wellbeing.sqlite3")).unwrap();
        for name in ["site_example.com.png", "editor.exe.png"] {
            std::fs::write(folder.join("icons").join(name), "").unwrap();
        }
        store.save_app("example.com", "example.com", "").unwrap();
        store.save_app("editor.exe", "Editor", "").unwrap();
        store.clear_history(Some(Local::now().date_naive())).unwrap();
        assert_eq!(std::fs::read_dir(folder.join("icons")).unwrap().count(), 2);
        store.clear_history(None).unwrap();
        let left: Vec<_> = std::fs::read_dir(folder.join("icons")).unwrap().map(|f| f.unwrap().file_name()).collect();
        let named: String = store.db.query_row("SELECT GROUP_CONCAT(app_id) FROM apps", [], |r| r.get(0)).unwrap();
        drop(store);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!((left, named), (vec!["editor.exe.png".into()], "editor.exe".into()));
    }

    #[test]
    fn known_items_merge_usage_rules_and_better_names() {
        let store = store();
        let now = chrono::Utc::now();
        let span = (now - Duration::seconds(5), now);
        store.add_app_time("rdr2.exe", "Rdr2", span, false, false).unwrap();
        store.add_app_time("lockapp.exe", "Lockapp", span, false, false).unwrap();
        store.add_site_time("report.pdf", span, true).unwrap();
        // Looked for and not found, then seen running, then seen again under a worse name.
        store.save_app("rdr2.exe", "Rdr2", "").unwrap();
        store.save_app("rdr2.exe", "Red Dead Redemption 2", "shell:AppsFolder\\rdr2").unwrap();
        store.save_app("rdr2.exe", "Launcher", r"C:\rdr2.exe").unwrap();
        store.save_rule(&rule(Kind::Site, "youtube.com")).unwrap();
        let known = store.known().unwrap();
        let names: Vec<_> = known.iter().map(|k| k.rule.name.as_str()).collect();
        assert_eq!(names, ["Red Dead Redemption 2", "youtube.com"]);
        assert_eq!(known[0].rule.category, Category::Games);
        assert_eq!(known[1].rule.limit_minutes, Some(45));
    }

    #[test]
    fn csv_export_quotes_names() {
        let store = store();
        let now = chrono::Utc::now();
        store.add_app_open("a,b.exe", "The \"A, B\" app", now).unwrap();
        let csv = store.export_csv().unwrap();
        assert!(csv.starts_with("\u{feff}day,hour,app_id"));
        assert!(csv.contains(r#","a,b.exe","The ""A, B"" app",0.0,1,"#));
    }
}
