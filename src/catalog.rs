//! What we know about common apps and websites, and how to recognise a website from a window title.

use crate::model::{
    Category::{self, *},
    Kind,
};

const BROWSERS: &[&str] = &[
    "chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "opera_gx.exe", "vivaldi.exe", "arc.exe",
    "waterfox.exe",
];

/// Never minimized, whatever the rules say.
const PROTECTED: &[&str] = &[
    "explorer.exe", "searchhost.exe", "shellhost.exe", "shellexperiencehost.exe", "startmenuexperiencehost.exe",
    "lockapp.exe", "logonui.exe", "taskmgr.exe", "systemsettings.exe", "digitalwellbeing.exe", "digital wellbeing.exe",
];

const MEDIA_APPS: &[&str] = &[
    "vlc.exe", "mpc-hc.exe", "mpc-hc64.exe", "mpv.exe", "potplayer.exe", "potplayer64.exe", "wmplayer.exe",
    "microsoft.media.player.exe", "movies.exe", "netflix.exe", "spotify.exe", "kmplayer.exe", "gom.exe", "plex.exe",
    "kodi.exe", "foobar2000.exe", "aimp.exe", "musicbee.exe", "itunes.exe", "primevideo.exe", "disneyplus.exe",
    "hulu.exe", "apple tv.exe",
];

/// Names Windows reports badly, and categories a keyword cannot guess.
const APPS: &[(&str, &str, Category)] = &[
    ("chrome.exe", "Google Chrome", Other),
    ("msedge.exe", "Microsoft Edge", Other),
    ("firefox.exe", "Firefox", Other),
    ("code.exe", "VS Code", Productive),
    ("antigravity ide.exe", "Antigravity IDE", Productive),
    ("idea64.exe", "IntelliJ IDEA", Productive),
    ("windowsterminal.exe", "Terminal", Productive),
    ("claude.exe", "Claude", Productive),
    ("notion.exe", "Notion", Productive),
    ("figma.exe", "Figma", Productive),
    ("obs64.exe", "OBS Studio", Productive),
    ("winword.exe", "Word", Productive),
    ("excel.exe", "Excel", Productive),
    ("powerpnt.exe", "PowerPoint", Productive),
    ("notepad.exe", "Notepad", Productive),
    ("discord.exe", "Discord", Social),
    ("slack.exe", "Slack", Communication),
    ("teams.exe", "Microsoft Teams", Communication),
    ("ms-teams.exe", "Microsoft Teams", Communication),
    ("msteams.exe", "Microsoft Teams", Communication),
    ("zoom.exe", "Zoom", Communication),
    ("outlook.exe", "Outlook", Communication),
    ("olk.exe", "Outlook", Communication),
    ("telegram.exe", "Telegram", Communication),
    ("whatsapp.exe", "WhatsApp", Communication),
    ("whatsapp.root.exe", "WhatsApp", Communication),
    ("spotify.exe", "Spotify", Entertainment),
    ("vlc.exe", "VLC", Entertainment),
    ("microsoft.media.player.exe", "Media Player", Entertainment),
    ("steam.exe", "Steam", Games),
    ("steamwebhelper.exe", "Steam", Games),
    ("explorer.exe", "File Explorer", Utilities),
    ("taskmgr.exe", "Task Manager", Utilities),
    ("systemsettings.exe", "Windows Settings", Utilities),
    ("applicationframehost.exe", "Windows app", Utilities),
    ("shellhost.exe", "Windows quick settings", Utilities),
    ("shellexperiencehost.exe", "Windows notifications", Utilities),
    ("startmenuexperiencehost.exe", "Start menu", Utilities),
    ("searchhost.exe", "Windows Search", Utilities),
    ("digitalwellbeing.exe", "Digital Wellbeing", Utilities),
    ("digital wellbeing.exe", "Digital Wellbeing", Utilities),
];

const KEYWORDS: &[(Category, &[&str])] = &[
    (Games, &[
        "game", "gaming", "steam", "minecraft", "roblox", "epicgames", "subnautica", "valorant", "fortnite", "unreal",
        "gta", "rdr2", "overwatch", "league", "cyberpunk", "witcher", "genshin", "csgo", "cs2", "dota", "dota2",
        "battlenet", "riotclient", "brawlhalla",
    ]),
    (Productive, &[
        "code", "ide", "studio", "studio64", "devenv", "pycharm", "pycharm64", "intellij", "clion", "clion64", "rider",
        "rider64", "webstorm", "sublime", "terminal", "powershell", "notepad", "antigravity", "postman", "git", "bash",
        "vim", "nvim", "cursor", "unity", "blender",
    ]),
];

/// (name as it appears in page titles, domain, category, the name is also an ordinary word)
const SITES: &[(&str, &str, Category, bool)] = &[
    ("YouTube Music", "music.youtube.com", Entertainment, false),
    ("YouTube", "youtube.com", Entertainment, false),
    ("Netflix", "netflix.com", Entertainment, false),
    ("Twitch", "twitch.tv", Entertainment, false),
    ("Prime Video", "primevideo.com", Entertainment, false),
    ("Disney+", "disneyplus.com", Entertainment, false),
    ("Hulu", "hulu.com", Entertainment, false),
    ("Hotstar", "hotstar.com", Entertainment, false),
    ("JioCinema", "jiocinema.com", Entertainment, false),
    ("Spotify", "spotify.com", Entertainment, false),
    ("SoundCloud", "soundcloud.com", Entertainment, false),
    ("Kick", "kick.com", Entertainment, true),
    ("Reddit", "reddit.com", Social, false),
    ("X", "x.com", Social, true),
    ("Twitter", "x.com", Social, false),
    ("Facebook", "facebook.com", Social, false),
    ("Instagram", "instagram.com", Social, false),
    ("LinkedIn", "linkedin.com", Social, false),
    ("Threads", "threads.net", Social, true),
    ("Bluesky", "bsky.app", Social, false),
    ("TikTok", "tiktok.com", Social, false),
    ("Pinterest", "pinterest.com", Social, false),
    ("Discord", "discord.com", Social, true),
    ("Quora", "quora.com", Social, false),
    ("Medium", "medium.com", Social, true),
    ("Substack", "substack.com", Social, false),
    ("WhatsApp", "web.whatsapp.com", Communication, false),
    ("Telegram", "web.telegram.org", Communication, false),
    ("Gmail", "mail.google.com", Communication, false),
    ("Outlook", "outlook.live.com", Communication, true),
    ("Google Meet", "meet.google.com", Communication, false),
    ("Slack", "slack.com", Communication, true),
    ("Zoom", "zoom.us", Communication, true),
    ("GitHub", "github.com", Productive, false),
    ("GitLab", "gitlab.com", Productive, false),
    ("Bitbucket", "bitbucket.org", Productive, false),
    ("Stack Overflow", "stackoverflow.com", Productive, false),
    ("Stack Exchange", "stackexchange.com", Productive, false),
    ("LeetCode", "leetcode.com", Productive, false),
    ("HackerRank", "hackerrank.com", Productive, false),
    ("GeeksforGeeks", "geeksforgeeks.org", Productive, false),
    ("W3Schools", "w3schools.com", Productive, false),
    ("MDN Web Docs", "developer.mozilla.org", Productive, false),
    ("MDN", "developer.mozilla.org", Productive, true),
    ("Hacker News", "news.ycombinator.com", Social, false),
    ("ChatGPT", "chatgpt.com", Productive, false),
    ("Claude", "claude.ai", Productive, true),
    ("Google Gemini", "gemini.google.com", Productive, false),
    ("Gemini", "gemini.google.com", Productive, true),
    ("Perplexity", "perplexity.ai", Productive, true),
    ("DeepSeek", "deepseek.com", Productive, false),
    ("Microsoft Copilot", "copilot.microsoft.com", Productive, false),
    ("Copilot", "copilot.microsoft.com", Productive, true),
    ("Hugging Face", "huggingface.co", Productive, false),
    ("Kaggle", "kaggle.com", Productive, false),
    ("Vercel", "vercel.com", Productive, false),
    ("Netlify", "netlify.com", Productive, false),
    ("Supabase", "supabase.com", Productive, false),
    ("Firebase", "firebase.google.com", Productive, false),
    ("Docker", "docker.com", Productive, true),
    ("Google Docs", "docs.google.com", Productive, false),
    ("Google Sheets", "sheets.google.com", Productive, false),
    ("Google Slides", "slides.google.com", Productive, false),
    ("Google Drive", "drive.google.com", Productive, false),
    ("Google Calendar", "calendar.google.com", Productive, false),
    ("Notion", "notion.so", Productive, true),
    ("Figma", "figma.com", Productive, false),
    ("Canva", "canva.com", Productive, false),
    ("Trello", "trello.com", Productive, false),
    ("Asana", "asana.com", Productive, true),
    ("Jira", "atlassian.net", Productive, false),
    ("Linear", "linear.app", Productive, true),
    ("Miro", "miro.com", Productive, true),
    ("Wikipedia", "wikipedia.org", Productive, false),
    ("Coursera", "coursera.org", Productive, false),
    ("Udemy", "udemy.com", Productive, false),
    ("Khan Academy", "khanacademy.org", Productive, false),
    ("Duolingo", "duolingo.com", Productive, false),
    ("Google Search", "google.com", Utilities, false),
    ("DuckDuckGo", "duckduckgo.com", Utilities, false),
    ("Bing", "bing.com", Utilities, true),
    ("Yahoo", "yahoo.com", Utilities, false),
    ("Amazon", "amazon.com", Other, true),
    ("Flipkart", "flipkart.com", Other, false),
    ("eBay", "ebay.com", Other, false),
    ("AliExpress", "aliexpress.com", Other, false),
    ("Etsy", "etsy.com", Other, false),
    ("Swiggy", "swiggy.com", Other, false),
    ("Zomato", "zomato.com", Other, false),
    ("The New York Times", "nytimes.com", Other, false),
    ("BBC News", "bbc.com", Other, false),
    ("CNN", "cnn.com", Other, true),
    ("The Verge", "theverge.com", Other, true),
    ("TechCrunch", "techcrunch.com", Other, false),
    ("WIRED", "wired.com", Other, true),
    ("Bloomberg", "bloomberg.com", Other, true),
];

/// Files opened in a browser put their name in the title; these are not websites.
const FILE_EXTENSIONS: &[&str] = &[
    "exe", "dll", "zip", "rar", "png", "jpg", "jpeg", "gif", "webp", "svg", "pdf", "txt", "md", "csv", "json", "xml",
    "html", "htm", "css", "js", "ts", "tsx", "jsx", "py", "rs", "java", "cpp", "cs", "php", "sh", "log", "doc", "docx",
    "ppt", "pptx", "xls", "xlsx", "mp3", "mp4", "mkv", "mov", "avi", "webm", "ipynb",
];

pub fn is_browser(app_id: &str) -> bool {
    BROWSERS.contains(&app_id)
}

pub fn is_protected(app_id: &str) -> bool {
    PROTECTED.contains(&app_id)
}

pub fn is_lock_screen(app_id: &str) -> bool {
    ["lockapp.exe", "logonui.exe"].contains(&app_id)
}

pub fn is_media_app(app_id: &str) -> bool {
    MEDIA_APPS.contains(&app_id)
}

pub fn app_name(app_id: &str) -> Option<&'static str> {
    APPS.iter().find(|a| a.0 == app_id).map(|a| a.1)
}

/// What a website calls itself, which is also what its app is called.
pub fn site_name(domain: &str) -> Option<&'static str> {
    SITES.iter().find(|s| s.1 == domain).map(|s| s.0)
}

/// "rust_analyzer.exe" becomes "Rust Analyzer".
pub fn name_from_id(app_id: &str) -> String {
    let words = app_id.trim_end_matches(".exe").split(['_', '-', '.', ' ']).filter(|w| !w.is_empty());
    let capitalized = words.map(|word| {
        let mut chars = word.chars();
        chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
    });
    capitalized.collect::<Vec<String>>().join(" ")
}

pub fn default_category(kind: Kind, id: &str) -> Category {
    if kind == Kind::Site {
        return SITES.iter().find(|s| s.1 == id).map_or(Other, |s| s.2);
    }
    if let Some(app) = APPS.iter().find(|a| a.0 == id) {
        return app.2;
    }
    // Short keywords must be whole words: "ide" is not in "video".
    let words: Vec<&str> = id.split(|c: char| !c.is_alphanumeric()).collect();
    let matches = |k: &&str| words.contains(k) || (k.len() > 5 && id.contains(*k));
    KEYWORDS.iter().find(|(_, list)| list.iter().any(matches)).map_or(Other, |k| k.0)
}

/// Accepts "youtube.com", "www.YouTube.com" or a pasted address, and returns the bare domain.
pub fn normalize_domain(input: &str) -> Option<String> {
    let input = input.trim();
    let host = input.split_once("://").map_or(input, |(_, rest)| rest).split(['/', '?', '#', ':']).next()?;
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let (_, tld) = host.rsplit_once('.')?;
    let label_ok = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    let valid = host.split('.').all(label_ok)
        && tld.len() >= 2
        && tld.bytes().all(|b| b.is_ascii_alphabetic())
        && !FILE_EXTENSIONS.contains(&tld);
    valid.then(|| host.to_owned())
}

/// Accepts a process name such as "discord.exe".
pub fn normalize_app_id(input: &str) -> Option<String> {
    let id = input.trim().to_lowercase();
    let valid = id.len() > 4
        && id.len() <= 128
        && id.ends_with(".exe")
        && !id.contains(|c: char| c.is_control() || "<>:\"/\\|?*".contains(c));
    valid.then_some(id)
}

pub fn site_from_title(title: &str) -> Option<String> {
    // Sites put their own name at the end of the title, so look there first.
    let mut rest = title;
    loop {
        let cut = [" - ", " – ", " — ", " | ", " · ", " • ", " / ", ": "]
            .iter()
            .filter_map(|sep| rest.rfind(sep).map(|at| (at, sep.len())))
            .max();
        let segment = cut.map_or(rest, |(at, len)| &rest[at + len..]).trim();
        // "(3) WhatsApp" is WhatsApp with three unread messages.
        let segment = segment.strip_prefix('(').and_then(|s| s.split_once(") ")).map_or(segment, |(_, name)| name);
        if let Some(site) = SITES.iter().find(|s| s.0 == segment) {
            return Some(site.1.to_owned());
        }
        match cut {
            Some((at, _)) => rest = &rest[..at],
            None => break,
        }
    }
    if let Some(site) = SITES.iter().find(|s| !s.3 && title.contains(s.0)) {
        return Some(site.1.to_owned());
    }
    title
        .split_whitespace()
        .filter(|word| !word.contains('@'))
        .flat_map(|word| word.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-')))
        .find_map(|word| normalize_domain(word.trim_matches(['.', '-'])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_are_recognised_from_browser_titles() {
        for (title, expected) in [
            ("Lo-fi beats - YouTube - Google Chrome", Some("youtube.com")),
            ("How GitHub works - YouTube - Google Chrome", Some("youtube.com")),
            ("Reddit - Dive into anything - Microsoft Edge", Some("reddit.com")),
            ("(2) Home / X - Google Chrome", Some("x.com")),
            ("(5) WhatsApp - Google Chrome", Some("web.whatsapp.com")),
            ("Inbox (3) - someone@example.com - Gmail - Google Chrome", Some("mail.google.com")),
            ("docs.python.org - Google Chrome", Some("docs.python.org")),
            ("Amazon.in: headphones - Google Chrome", Some("amazon.in")),
            ("Trip plan - Claude - Google Chrome", Some("claude.ai")),
            // Ordinary words and local files are not websites.
            ("Linear algebra, lecture 4 - Google Chrome", None),
            ("Zoom lens buying guide - Google Chrome", None),
            ("offer-letter.pdf - Google Chrome", None),
            ("Contact someone@example.com - Google Chrome", None),
            ("New Tab - Google Chrome", None),
        ] {
            assert_eq!(site_from_title(title).as_deref(), expected, "{title}");
        }
    }

    #[test]
    fn typed_domains_and_process_names_are_validated() {
        assert_eq!(normalize_domain("WWW.Example.com.").as_deref(), Some("example.com"));
        assert_eq!(normalize_domain("https://www.youtube.com/watch?v=1").as_deref(), Some("youtube.com"));
        for bad in ["localhost", "", "a b.com", "-x.com", "report.pdf", "10.0.0.1"] {
            assert_eq!(normalize_domain(bad), None, "{bad}");
        }
        assert_eq!(normalize_app_id("  Antigravity IDE.exe ").as_deref(), Some("antigravity ide.exe"));
        assert_eq!(normalize_app_id("notepad++.exe").as_deref(), Some("notepad++.exe"));
        for bad in ["bad/app.exe", "bad:app.exe", "   ", ".exe", "discord"] {
            assert_eq!(normalize_app_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn categories_and_names_have_sensible_defaults() {
        for (id, expected) in [
            ("steam.exe", Games),
            ("subnautica2-win64-shipping.exe", Games),
            ("code.exe", Productive),
            ("my-ide.exe", Productive),
            ("videoeditor.exe", Other),
            ("communityhub.exe", Other),
        ] {
            assert_eq!(default_category(Kind::App, id), expected, "{id}");
        }
        assert_eq!(default_category(Kind::Site, "github.com"), Productive);
        assert_eq!(default_category(Kind::Site, "unknown.example"), Other);
        assert_eq!(name_from_id("rust_analyzer.exe"), "Rust Analyzer");
    }
}
