#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context, Result};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Image, Layout, Margin, Pos2, Rect, RichText,
    Sense, Stroke, TextureHandle, TextureOptions, Vec2,
};
use glob::glob;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon as TrayIcon, TrayIconBuilder,
};

const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
const MANIFEST_YAML: &str = include_str!("../manifest.yaml");
const GITHUB_URL: &str = "https://github.com/panikida";
const TELEGRAM_URL: &str = "https://t.me/painkida";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CustomGame {
    name: String,
    folder: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum SortMode {
    SavedFirst,
    Alphabetical,
    SizeDesc,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppConfig {
    #[serde(default)]
    custom_vault_dir: Option<String>,
    #[serde(default)]
    custom_games: Vec<CustomGame>,
    #[serde(default)]
    auto_backup_mins: u32,
    #[serde(default)]
    max_snapshots: usize,
    #[serde(default = "def_true")]
    minimize_to_tray: bool,
    #[serde(default = "def_true")]
    accent_border: bool,
    #[serde(default = "def_radius")]
    corner_radius: u8,
    #[serde(default = "def_zstd")]
    zstd_level: i32,
    #[serde(default = "def_true")]
    make_bak: bool,
    #[serde(default = "def_true")]
    auto_covers: bool,
    #[serde(default)]
    snow: bool,
    #[serde(default = "def_snow")]
    snow_count: usize,
    #[serde(default)]
    confirm_restore: bool,
    #[serde(default = "def_true")]
    backup_before_restore: bool,
    #[serde(default = "def_sort")]
    sort_mode: SortMode,
}

fn def_true() -> bool { true }
fn def_radius() -> u8 { 10 }
fn def_zstd() -> i32 { 3 }
fn def_snow() -> usize { 60 }
fn def_sort() -> SortMode { SortMode::SavedFirst }

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            custom_vault_dir: None,
            custom_games: Vec::new(),
            auto_backup_mins: 0,
            max_snapshots: 0,
            minimize_to_tray: true,
            accent_border: true,
            corner_radius: 10,
            zstd_level: 3,
            make_bak: true,
            auto_covers: true,
            snow: false,
            snow_count: 60,
            confirm_restore: false,
            backup_before_restore: true,
            sort_mode: SortMode::SavedFirst,
        }
    }
}

fn app_dir() -> PathBuf {
    let dir = dirs::data_dir()
        .or_else(dirs::config_dir)
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("RelicSave");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn load_cfg() -> AppConfig {
    fs::read_to_string(app_dir().join("config.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_cfg(cfg: &AppConfig) {
    if let Ok(j) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(app_dir().join("config.json"), j);
    }
}

fn vault_file(cfg: &AppConfig) -> PathBuf {
    let dir = cfg
        .custom_vault_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(app_dir);
    let _ = fs::create_dir_all(&dir);
    dir.join("relicsave_vault.db")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    Ru,
    En,
}

impl Lang {
    fn code(self) -> &'static str {
        match self { Lang::Ru => "RU", Lang::En => "EN" }
    }
    fn toggle(self) -> Self {
        match self { Lang::Ru => Lang::En, Lang::En => Lang::Ru }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Theme {
    Gold,
    Cyan,
    Emerald,
    Crimson,
}

#[derive(Debug, Clone, Copy)]
struct Palette {
    bg: Color32,
    side: Color32,
    card: Color32,
    hover: Color32,
    border: Color32,
    accent: Color32,
    accent_subtle: Color32,
    accent_fg: Color32,
    text: Color32,
    muted: Color32,
}

impl Theme {
    fn all() -> [Theme; 4] {
        [Theme::Gold, Theme::Cyan, Theme::Emerald, Theme::Crimson]
    }
    fn name(self) -> &'static str {
        match self {
            Theme::Gold => "Relic Gold",
            Theme::Cyan => "Frost Cyan",
            Theme::Emerald => "Emerald",
            Theme::Crimson => "Crimson",
        }
    }
    fn pal(self) -> Palette {
        match self {
            Theme::Gold => Palette {
                bg: Color32::from_rgb(17, 17, 20),
                side: Color32::from_rgb(12, 12, 14),
                card: Color32::from_rgb(24, 24, 28),
                hover: Color32::from_rgb(35, 35, 42),
                border: Color32::from_rgb(40, 40, 48),
                accent: Color32::from_rgb(245, 197, 24),
                accent_subtle: Color32::from_rgba_unmultiplied(245, 197, 24, 90),
                accent_fg: Color32::from_rgb(17, 17, 20),
                text: Color32::from_rgb(244, 244, 246),
                muted: Color32::from_rgb(142, 142, 154),
            },
            Theme::Cyan => Palette {
                bg: Color32::from_rgb(13, 18, 24),
                side: Color32::from_rgb(9, 13, 18),
                card: Color32::from_rgb(20, 28, 37),
                hover: Color32::from_rgb(29, 41, 54),
                border: Color32::from_rgb(35, 49, 64),
                accent: Color32::from_rgb(56, 189, 248),
                accent_subtle: Color32::from_rgba_unmultiplied(56, 189, 248, 90),
                accent_fg: Color32::from_rgb(9, 13, 18),
                text: Color32::from_rgb(240, 247, 255),
                muted: Color32::from_rgb(138, 159, 181),
            },
            Theme::Emerald => Palette {
                bg: Color32::from_rgb(14, 19, 16),
                side: Color32::from_rgb(10, 14, 11),
                card: Color32::from_rgb(20, 29, 24),
                hover: Color32::from_rgb(29, 42, 35),
                border: Color32::from_rgb(36, 51, 43),
                accent: Color32::from_rgb(16, 185, 129),
                accent_subtle: Color32::from_rgba_unmultiplied(16, 185, 129, 90),
                accent_fg: Color32::from_rgb(10, 14, 11),
                text: Color32::from_rgb(236, 253, 245),
                muted: Color32::from_rgb(136, 163, 150),
            },
            Theme::Crimson => Palette {
                bg: Color32::from_rgb(20, 15, 17),
                side: Color32::from_rgb(15, 11, 12),
                card: Color32::from_rgb(30, 22, 25),
                hover: Color32::from_rgb(42, 31, 35),
                border: Color32::from_rgb(53, 38, 43),
                accent: Color32::from_rgb(244, 63, 94),
                accent_subtle: Color32::from_rgba_unmultiplied(244, 63, 94, 90),
                accent_fg: Color32::WHITE,
                text: Color32::from_rgb(255, 241, 242),
                muted: Color32::from_rgb(168, 142, 147),
            },
        }
    }
}

const GREEN: Color32 = Color32::from_rgb(52, 199, 89);
const RED: Color32 = Color32::from_rgb(255, 69, 58);

#[derive(Debug, Clone)]
struct Snowflake {
    x_norm: f32,
    y_norm: f32,
    speed: f32,
    radius: f32,
    phase: f32,
    alpha: u8,
}

fn make_snowflakes(count: usize) -> Vec<Snowflake> {
    let mut seed: u64 = 0x2027_0101_CAFE_BABE;
    let mut next = || -> f32 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((seed >> 32) as u32 as f32) / (u32::MAX as f32)
    };
    (0..count)
        .map(|_| Snowflake {
            x_norm: next(),
            y_norm: next(),
            speed: 0.04 + next() * 0.08,
            radius: 1.4 + next() * 2.2,
            phase: next() * std::f32::consts::TAU,
            alpha: (100.0 + next() * 120.0) as u8,
        })
        .collect()
}

#[derive(Deserialize)]
struct GameEntry {
    #[serde(default)]
    files: HashMap<String, FileRule>,
    #[serde(default)]
    steam: Option<SteamMeta>,
}

#[derive(Deserialize)]
struct SteamMeta {
    #[serde(default)]
    id: Option<u64>,
}

#[derive(Deserialize)]
struct FileRule {
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Clone)]
struct SaveFile {
    game: String,
    path: PathBuf,
    size: u64,
}

#[derive(Clone)]
struct Snapshot {
    id: i64,
    game: String,
    ts: i64,
    files: usize,
    raw: u64,
    note: String,
    pinned: bool,
}

#[derive(Clone, Default)]
struct Stats {
    snaps: usize,
    blobs: usize,
    raw: u64,
    comp: u64,
    db_size: u64,
    last_ts: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Games,
    Disk,
    Backups,
    Settings,
}

enum Event {
    Scanned(BTreeMap<String, Vec<SaveFile>>, HashMap<String, u64>, usize),
    Progress(usize, usize, String),
    BackedUp(Result<(usize, usize), String>),
    Restored(String, i64, Result<usize, String>),
    Cover(String, Vec<u8>, u32, u32),
}

struct SysPaths {
    home: String,
    roaming: String,
    local: String,
    low: String,
    docs: String,
}

impl SysPaths {
    fn new() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).to_string_lossy().into_owned();
        let roaming = dirs::config_dir().unwrap_or_else(|| PathBuf::from(&home)).to_string_lossy().into_owned();
        let local = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(&home)).to_string_lossy().into_owned();
        let low = Path::new(&home).join("AppData").join("LocalLow").to_string_lossy().into_owned();
        let docs = dirs::document_dir().unwrap_or_else(|| Path::new(&home).join("Documents")).to_string_lossy().into_owned();
        Self { home, roaming, local, low, docs }
    }

    fn resolve(&self, pat: &str) -> String {
        let s = pat
            .replace("<home>", &self.home)
            .replace("<winAppData>", &self.roaming)
            .replace("<winLocalAppData>", &self.local)
            .replace("<winLocalAppDataLow>", &self.low)
            .replace("<winDocuments>", &self.docs)
            .replace("<xdgData>", &self.local)
            .replace("<xdgConfig>", &self.roaming);
        if cfg!(windows) { s.replace('/', "\\") } else { s.replace('\\', "/") }
    }

    fn portable(&self, abs: &Path) -> String {
        let raw = abs.to_string_lossy().into_owned();
        for (p, tok) in [
            (&self.low, "<winLocalAppDataLow>"),
            (&self.local, "<winLocalAppData>"),
            (&self.roaming, "<winAppData>"),
            (&self.docs, "<winDocuments>"),
            (&self.home, "<home>"),
        ] {
            if !p.is_empty() && raw.starts_with(p) {
                return format!("{tok}{}", raw[p.len()..].replace('\\', "/"));
            }
        }
        raw
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() { walk(&p, out); } else if p.is_file() { out.push(p); }
        }
    }
}

fn scan_all(custom: &[CustomGame]) -> (BTreeMap<String, Vec<SaveFile>>, HashMap<String, u64>, usize) {
    let manifest: HashMap<String, GameEntry> = serde_yaml::from_str(MANIFEST_YAML).unwrap_or_default();
    let total = manifest.len() + custom.len();
    let mut found: BTreeMap<String, Vec<SaveFile>> = BTreeMap::new();
    let mut steam_ids = HashMap::new();
    let sp = SysPaths::new();

    for (name, entry) in &manifest {
        if let Some(id) = entry.steam.as_ref().and_then(|s| s.id) {
            steam_ids.insert(name.clone(), id);
        }
        for (pat, rule) in &entry.files {
            if !rule.tags.is_empty() && !rule.tags.iter().any(|t| t == "save") { continue; }
            let res = sp.resolve(pat);
            if res.contains('<') { continue; }
            let prefix = res.find(['*', '?', '[']).and_then(|i| res[..i].rfind(['\\', '/']).map(|s| &res[..s])).unwrap_or(&res);
            if !prefix.is_empty() && !Path::new(prefix).exists() { continue; }
            if let Ok(paths) = glob(&res) {
                for p in paths.flatten() {
                    if p.is_file() {
                        if let Ok(m) = fs::metadata(&p) {
                            found.entry(name.clone()).or_default().push(SaveFile { game: name.clone(), path: p, size: m.len() });
                        }
                    } else if p.is_dir() {
                        let mut sub = Vec::new();
                        walk(&p, &mut sub);
                        for f in sub {
                            if let Ok(m) = fs::metadata(&f) {
                                found.entry(name.clone()).or_default().push(SaveFile { game: name.clone(), path: f, size: m.len() });
                            }
                        }
                    }
                }
            }
        }
    }

    for c in custom {
        let p = PathBuf::from(sp.resolve(c.folder.trim()));
        if p.is_file() {
            if let Ok(m) = fs::metadata(&p) {
                found.entry(c.name.clone()).or_default().push(SaveFile { game: c.name.clone(), path: p, size: m.len() });
            }
        } else if p.is_dir() {
            let mut sub = Vec::new();
            walk(&p, &mut sub);
            for f in sub {
                if let Ok(m) = fs::metadata(&f) {
                    found.entry(c.name.clone()).or_default().push(SaveFile { game: c.name.clone(), path: f, size: m.len() });
                }
            }
        }
    }
    (found, steam_ids, total)
}

fn open_db(db: &Path) -> Result<Connection> {
    if let Some(p) = db.parent() { let _ = fs::create_dir_all(p); }
    let conn = Connection::open(db)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;
        CREATE TABLE IF NOT EXISTS blobs(sha256 TEXT PRIMARY KEY, raw_size INT NOT NULL, compressed_size INT NOT NULL, data BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS snapshots(id INTEGER PRIMARY KEY AUTOINCREMENT, game_name TEXT NOT NULL, created_at INT NOT NULL, note TEXT NOT NULL DEFAULT '', pinned INT NOT NULL DEFAULT 0);
        CREATE TABLE IF NOT EXISTS snapshot_files(id INTEGER PRIMARY KEY AUTOINCREMENT, snapshot_id INT NOT NULL, original_path TEXT NOT NULL, sha256 TEXT NOT NULL, FOREIGN KEY(snapshot_id) REFERENCES snapshots(id) ON DELETE CASCADE);
        CREATE TABLE IF NOT EXISTS game_covers(game_name TEXT PRIMARY KEY, image_data BLOB NOT NULL, updated_at INT NOT NULL);",
    )?;
    let _ = conn.execute("ALTER TABLE snapshots ADD COLUMN note TEXT NOT NULL DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE snapshots ADD COLUMN pinned INT NOT NULL DEFAULT 0", []);
    Ok(conn)
}

fn fetch_cover(game: &str, steam_id: Option<u64>) -> Option<Vec<u8>> {
    if let Some(id) = steam_id {
        for p in [
            format!(r"C:\Program Files (x86)\Steam\appcache\librarycache\{id}_header.jpg"),
            format!(r"C:\Program Files (x86)\Steam\appcache\librarycache\{id}\header.jpg"),
            format!(r"D:\Steam\appcache\librarycache\{id}_header.jpg"),
            format!(r"D:\SteamLibrary\appcache\librarycache\{id}_header.jpg"),
        ] {
            if let Ok(b) = fs::read(&p) {
                if image::load_from_memory(&b).is_ok() { return Some(b); }
            }
        }
    }
    let get = |url: &str| -> Option<Vec<u8>> {
        let r = ureq::get(url).header("User-Agent", "RelicSave/0.4.0").call().ok()?;
        let mut buf = Vec::new();
        r.into_body().as_reader().take(4 * 1024 * 1024).read_to_end(&mut buf).ok()?;
        image::load_from_memory(&buf).ok()?;
        Some(buf)
    };
    if let Some(id) = steam_id {
        if let Some(b) = get(&format!("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{id}/header.jpg")) {
            return Some(b);
        }
    }
    let q: String = game.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else if b == b' ' { "%20".into() } else { format!("%{b:02X}") }).collect();
    let json_r = ureq::get(&format!("https://store.steampowered.com/api/storesearch/?term={q}&l=english&cc=US")).call().ok()?;
    let mut jbuf = Vec::new();
    json_r.into_body().as_reader().take(512 * 1024).read_to_end(&mut jbuf).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&jbuf).ok()?;
    let id = v["items"][0]["id"].as_u64()?;
    get(&format!("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{id}/header.jpg"))
}

fn do_backup(db: &Path, saves: &[SaveFile], lvl: i32, keep: usize, note: &str, tx: &Sender<Event>, ctx: &egui::Context) -> Result<(usize, usize)> {
    let mut by_game: BTreeMap<String, Vec<&SaveFile>> = BTreeMap::new();
    for s in saves { by_game.entry(s.game.clone()).or_default().push(s); }
    let mut conn = open_db(db)?;
    let tr = conn.transaction()?;
    let ts = now_unix();
    let sp = SysPaths::new();
    let mut g_cnt: usize = 0;
    let mut f_cnt: usize = 0;

    {
        let mut ins_snap = tr.prepare("INSERT INTO snapshots(game_name, created_at, note, pinned) VALUES(?1,?2,?3,0)")?;
        let mut chk_blob = tr.prepare("SELECT EXISTS(SELECT 1 FROM blobs WHERE sha256=?1)")?;
        let mut ins_blob = tr.prepare("INSERT INTO blobs(sha256, raw_size, compressed_size, data) VALUES(?1,?2,?3,?4)")?;
        let mut ins_file = tr.prepare("INSERT INTO snapshot_files(snapshot_id, original_path, sha256) VALUES(?1,?2,?3)")?;

        for (game, list) in &by_game {
            ins_snap.execute(params![game, ts, note])?;
            let sid = tr.last_insert_rowid();
            for item in list {
                let raw = fs::read(&item.path).with_context(|| format!("Read {}", item.path.display()))?;
                let hash = format!("{:x}", Sha256::digest(&raw));
                let ex: bool = chk_blob.query_row(params![&hash], |r| r.get(0))?;
                if !ex {
                    let comp = zstd::stream::encode_all(raw.as_slice(), lvl)?;
                    ins_blob.execute(params![&hash, raw.len() as i64, comp.len() as i64, comp])?;
                }
                ins_file.execute(params![sid, sp.portable(&item.path), &hash])?;
                f_cnt += 1;
                if f_cnt == 1 || f_cnt.is_multiple_of(15) || f_cnt == saves.len() {
                    let _ = tx.send(Event::Progress(f_cnt, saves.len(), game.clone()));
                    ctx.request_repaint();
                }
            }
            if keep > 0 {
                let mut st = tr.prepare("SELECT id FROM snapshots WHERE game_name=?1 AND pinned=0 ORDER BY created_at DESC, id DESC")?;
                let ids: Vec<i64> = st.query_map(params![game], |r| r.get(0))?.filter_map(|r| r.ok()).collect();
                for old in ids.into_iter().skip(keep) {
                    tr.execute("DELETE FROM snapshots WHERE id=?1", params![old])?;
                }
            }
            g_cnt += 1;
        }
        if keep > 0 {
            tr.execute("DELETE FROM blobs WHERE sha256 NOT IN (SELECT DISTINCT sha256 FROM snapshot_files)", [])?;
        }
    }
    tr.commit()?;
    Ok((g_cnt, f_cnt))
}

fn do_restore(db: &Path, sid: i64, bak: bool) -> Result<usize> {
    let conn = open_db(db)?;
    let sp = SysPaths::new();
    let mut st = conn.prepare("SELECT sf.original_path, b.data FROM snapshot_files sf JOIN blobs b ON b.sha256=sf.sha256 WHERE sf.snapshot_id=?1")?;
    let rows = st.query_map(params![sid], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
    let mut n = 0;
    for r in rows {
        let (p_str, comp) = r?;
        let target_str = sp.resolve(&p_str);
        let raw = zstd::stream::decode_all(comp.as_slice())?;
        let target = PathBuf::from(&target_str);
        if let Some(par) = target.parent() { fs::create_dir_all(par)?; }
        if bak && target.exists() { let _ = fs::copy(&target, format!("{target_str}.bak")); }
        fs::write(&target, raw)?;
        n += 1;
    }
    Ok(n)
}

#[derive(Serialize, Deserialize)]
struct Bundle {
    game: String,
    ts: i64,
    note: String,
    files: Vec<(String, Vec<u8>)>,
}

fn export_relic(db: &Path, sid: i64, out: &Path) -> Result<()> {
    let conn = open_db(db)?;
    let (game, ts, note): (String, i64, String) = conn.query_row("SELECT game_name, created_at, note FROM snapshots WHERE id=?1", params![sid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut st = conn.prepare("SELECT sf.original_path, b.data FROM snapshot_files sf JOIN blobs b ON b.sha256=sf.sha256 WHERE sf.snapshot_id=?1")?;
    let files = st.query_map(params![sid], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|r| r.ok()).collect();
    fs::write(out, zstd::stream::encode_all(serde_json::to_vec(&Bundle { game, ts, note, files })?.as_slice(), 3)?)?;
    Ok(())
}

fn import_relic(db: &Path, file: &Path) -> Result<String> {
    let b: Bundle = serde_json::from_slice(&zstd::stream::decode_all(fs::read(file)?.as_slice())?)?;
    let mut conn = open_db(db)?;
    let tr = conn.transaction()?;
    tr.execute("INSERT INTO snapshots(game_name, created_at, note, pinned) VALUES(?1,?2,?3,1)", params![&b.game, b.ts, &b.note])?;
    let sid = tr.last_insert_rowid();
    for (p, comp) in b.files {
        let dec = zstd::stream::decode_all(comp.as_slice())?;
        let h = format!("{:x}", Sha256::digest(&dec));
        tr.execute("INSERT OR IGNORE INTO blobs VALUES(?1,?2,?3,?4)", params![&h, dec.len() as i64, comp.len() as i64, comp])?;
        tr.execute("INSERT INTO snapshot_files(snapshot_id, original_path, sha256) VALUES(?1,?2,?3)", params![sid, p, &h])?;
    }
    tr.commit()?;
    Ok(b.game)
}

fn load_state(db: &Path) -> Result<(Vec<Snapshot>, Stats)> {
    let conn = open_db(db)?;
    let mut st = conn.prepare("SELECT s.id, s.game_name, s.created_at, COUNT(sf.id), COALESCE(SUM(b.raw_size),0), s.note, s.pinned FROM snapshots s LEFT JOIN snapshot_files sf ON sf.snapshot_id=s.id LEFT JOIN blobs b ON b.sha256=sf.sha256 GROUP BY s.id ORDER BY s.pinned DESC, s.created_at DESC, s.id DESC")?;
    let snaps: Vec<Snapshot> = st.query_map([], |r| Ok(Snapshot { id: r.get(0)?, game: r.get(1)?, ts: r.get(2)?, files: r.get::<_, i64>(3)? as usize, raw: r.get::<_, i64>(4)? as u64, note: r.get(5)?, pinned: r.get::<_, i64>(6)? != 0 }))?.filter_map(|r| r.ok()).collect();
    let (blobs, raw, comp): (i64, i64, i64) = conn.query_row("SELECT COUNT(*), COALESCE(SUM(raw_size),0), COALESCE(SUM(compressed_size),0) FROM blobs", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let db_size = fs::metadata(db).map(|m| m.len()).unwrap_or(0);
    let last_ts = snaps.iter().map(|s| s.ts).max();
    Ok((snaps.clone(), Stats { snaps: snaps.len(), blobs: blobs as usize, raw: raw as u64, comp: comp as u64, db_size, last_ts }))
}

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn fmt_bytes(b: u64, lang: Lang) -> String {
    let f = b as f64;
    match lang {
        Lang::Ru => if f >= 1_073_741_824.0 { format!("{:.2} ГБ", f / 1_073_741_824.0) } else if f >= 1_048_576.0 { format!("{:.1} МБ", f / 1_048_576.0) } else if f >= 1024.0 { format!("{:.0} КБ", f / 1024.0) } else { format!("{b} Б") },
        Lang::En => if f >= 1_073_741_824.0 { format!("{:.2} GB", f / 1_073_741_824.0) } else if f >= 1_048_576.0 { format!("{:.1} MB", f / 1_048_576.0) } else if f >= 1024.0 { format!("{:.0} KB", f / 1024.0) } else { format!("{b} B") },
    }
}

fn fmt_ago(ts: i64, lang: Lang) -> String {
    let d = (now_unix() - ts).max(0);
    match lang {
        Lang::Ru => if d < 60 { "только что".into() } else if d < 3600 { format!("{} мин. назад", d / 60) } else if d < 86400 { format!("{} ч. назад", d / 3600) } else { format!("{} дн. назад", d / 86400) },
        Lang::En => if d < 60 { "just now".into() } else if d < 3600 { format!("{}m ago", d / 60) } else if d < 86400 { format!("{}h ago", d / 3600) } else { format!("{}d ago", d / 86400) },
    }
}

fn open_dir(p: &Path) {
    let t = if p.is_file() { p.parent().unwrap_or(p) } else { p };
    #[cfg(target_os = "windows")]
    let _ = Command::new("explorer").arg(t).spawn();
}

fn open_url(u: &str) {
    #[cfg(target_os = "windows")]
    let _ = Command::new("cmd").args(["/C", "start", "", u]).spawn();
}

fn win_btn(ui: &mut egui::Ui, p: Palette, kind: u8, max: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(36.0, 28.0), Sense::click());
    let hov = resp.hovered();
    let (bg, fg) = if kind == 2 {
        if hov { (RED, Color32::WHITE) } else { (Color32::TRANSPARENT, p.muted) }
    } else if hov {
        (p.hover, p.text)
    } else {
        (Color32::TRANSPARENT, p.muted)
    };
    ui.painter().rect_filled(r, CornerRadius::same(6), bg);
    let c = r.center();
    let st = Stroke::new(1.5_f32, fg);
    if kind == 0 {
        ui.painter().line_segment([Pos2::new(c.x - 5.0, c.y), Pos2::new(c.x + 5.0, c.y)], st);
    } else if kind == 1 {
        let b = Rect::from_center_size(c, Vec2::splat(if max { 7.5 } else { 9.5 }));
        ui.painter().rect_stroke(b, CornerRadius::same(1), st, egui::StrokeKind::Inside);
    } else {
        ui.painter().line_segment([Pos2::new(c.x - 4.5, c.y - 4.5), Pos2::new(c.x + 4.5, c.y + 4.5)], st);
        ui.painter().line_segment([Pos2::new(c.x + 4.5, c.y - 4.5), Pos2::new(c.x - 4.5, c.y + 4.5)], st);
    }
    resp.clicked()
}

struct Tray {
    _t: tray_icon::TrayIcon,
    show: tray_icon::menu::MenuId,
    bak: tray_icon::menu::MenuId,
    quit: tray_icon::menu::MenuId,
}

struct App {
    logo: TextureHandle,
    cfg: AppConfig,
    dir_in: String,
    db: PathBuf,
    games_total: usize,
    tray: Option<Tray>,
    last_auto: Instant,
    add_modal: bool,
    new_name: String,
    new_dir: String,
    confirm_rest: Option<(i64, String)>,
    edit_note: Option<(i64, String)>,
    lang: Lang,
    theme: Theme,
    snow: Vec<Snowflake>,
    last_t: Instant,
    covers: HashMap<String, TextureHandle>,
    cov_req: HashSet<String>,
    steam: HashMap<String, u64>,
    wipe_until: Option<Instant>,
    scanning: bool,
    busy_io: bool,
    prog: Option<(usize, usize)>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    tab: Tab,
    query: String,
    saved_only: bool,
    rest_ok: HashMap<String, Instant>,
    found: BTreeMap<String, Vec<SaveFile>>,
    snaps: Vec<Snapshot>,
    stats: Stats,
    status: String,
    err: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, rgba: Vec<u8>, w: u32, h: u32) -> Self {
        let th = Theme::Gold;
        apply_theme(&cc.egui_ctx, th.pal());
        let logo = cc.egui_ctx.load_texture("logo", egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba), TextureOptions::LINEAR);
        let tray = TrayIcon::from_rgba(rgba, w, h).ok().and_then(|ic| {
            let m = Menu::new();
            let s = MenuItem::new("Open RelicSave", true, None);
            let b = MenuItem::new("Back Up All", true, None);
            let q = MenuItem::new("Exit", true, None);
            let _ = m.append(&s);
            let _ = m.append(&b);
            let _ = m.append(&q);
            TrayIconBuilder::new().with_menu(Box::new(m)).with_icon(ic).with_tooltip("RelicSave").build().ok().map(|t| Tray { _t: t, show: s.id().clone(), bak: b.id().clone(), quit: q.id().clone() })
        });
        let cfg = load_cfg();
        let db = vault_file(&cfg);
        let dir_in = db.parent().unwrap_or_else(|| Path::new(".")).to_string_lossy().into_owned();
        let (tx, rx) = mpsc::channel();
        let snow = make_snowflakes(cfg.snow_count);
        let mut app = Self {
            logo, cfg, dir_in, db, games_total: 0, tray, last_auto: Instant::now(), add_modal: false, new_name: String::new(), new_dir: String::new(),
            confirm_rest: None, edit_note: None, lang: Lang::Ru, theme: th, snow, last_t: Instant::now(), covers: HashMap::new(), cov_req: HashSet::new(),
            steam: HashMap::new(), wipe_until: None, scanning: false, busy_io: false, prog: None, tx, rx, tab: Tab::Games, query: String::new(),
            saved_only: false, rest_ok: HashMap::new(), found: BTreeMap::new(), snaps: Vec::new(), stats: Stats::default(), status: "Сканирование...".into(), err: false,
        };
        app.reload();
        app.start_scan(cc.egui_ctx.clone());
        app
    }

    fn t(&self, ru: &'static str, en: &'static str) -> &'static str {
        if self.lang == Lang::Ru { ru } else { en }
    }

    fn reload(&mut self) {
        if let Ok((s, st)) = load_state(&self.db) {
            self.snaps = s;
            self.stats = st;
        }
    }

    fn start_scan(&mut self, ctx: egui::Context) {
        if self.scanning || self.busy_io { return; }
        self.scanning = true;
        let custom = self.cfg.custom_games.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let (f, st, tot) = scan_all(&custom);
            let _ = tx.send(Event::Scanned(f, st, tot));
            ctx.request_repaint();
        });
    }

    fn req_cover(&mut self, game: &str, ctx: &egui::Context) {
        if self.covers.contains_key(game) || self.cov_req.contains(game) { return; }
        self.cov_req.insert(game.to_string());
        let g = game.to_string();
        let db = self.db.clone();
        let sid = self.steam.get(game).copied();
        let net = self.cfg.auto_covers;
        let tx = self.tx.clone();
        let c = ctx.clone();
        thread::spawn(move || {
            let cached = open_db(&db).ok().and_then(|cn| cn.query_row("SELECT image_data FROM game_covers WHERE game_name=?1", params![&g], |r| r.get::<_, Vec<u8>>(0)).ok());
            let bytes = cached.or_else(|| if net { fetch_cover(&g, sid).inspect(|b| { if let Ok(cn) = open_db(&db) { let _ = cn.execute("INSERT OR REPLACE INTO game_covers VALUES(?1,?2,?3)", params![&g, b, now_unix()]); } }) } else { None });
            if let Some(b) = bytes {
                if let Ok(img) = image::load_from_memory(&b) {
                    let r = img.into_rgba8();
                    let (w, h) = r.dimensions();
                    let _ = tx.send(Event::Cover(g, r.into_raw(), w, h));
                    c.request_repaint();
                }
            }
        });
    }

    fn start_bak(&mut self, saves: Vec<SaveFile>, note: String, ctx: &egui::Context) {
        if self.scanning || self.busy_io || saves.is_empty() { return; }
        self.busy_io = true;
        self.prog = Some((0, saves.len()));
        let (db, lvl, keep, tx, c) = (self.db.clone(), self.cfg.zstd_level, self.cfg.max_snapshots, self.tx.clone(), ctx.clone());
        thread::spawn(move || {
            let r = do_backup(&db, &saves, lvl, keep, &note, &tx, &c).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Event::BackedUp(r));
            c.request_repaint();
        });
    }

    fn exec_rest(&mut self, sid: i64, game: &str, ctx: &egui::Context) {
        if self.scanning || self.busy_io { return; }
        self.busy_io = true;
        let (db, bak, pre, cur, lvl, keep, g, tx, c) = (
            self.db.clone(), self.cfg.make_bak, self.cfg.backup_before_restore, self.found.get(game).cloned().unwrap_or_default(),
            self.cfg.zstd_level, self.cfg.max_snapshots, game.to_string(), self.tx.clone(), ctx.clone(),
        );
        thread::spawn(move || {
            if pre && !cur.is_empty() { let _ = do_backup(&db, &cur, lvl, keep, "Pre-restore", &tx, &c); }
            let r = do_restore(&db, sid, bak).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Event::Restored(g, sid, r));
            c.request_repaint();
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Event::Scanned(f, st, tot) => {
                    self.scanning = false;
                    self.found = f;
                    self.steam = st;
                    self.games_total = tot;
                    self.status = format!("{}: {}", self.t("Найдено игр", "Games found"), self.found.len());
                    self.err = false;
                }
                Event::Progress(d, t, g) => {
                    self.prog = Some((d, t));
                    self.status = format!("{d}/{t} • {g}");
                }
                Event::BackedUp(r) => {
                    self.busy_io = false;
                    self.prog = None;
                    match r {
                        Ok((g, f)) => { self.reload(); self.status = format!("✓ {}: {g} ({f})", self.t("Сохранено игр", "Backed up")); self.err = false; }
                        Err(e) => { self.status = e; self.err = true; }
                    }
                }
                Event::Restored(g, sid, r) => {
                    self.busy_io = false;
                    self.prog = None;
                    match r {
                        Ok(n) => { self.reload(); self.rest_ok.insert(g.clone(), Instant::now()); self.status = format!("✓ {g}: {n} (#{sid})"); self.err = false; }
                        Err(e) => { self.status = e; self.err = true; }
                    }
                }
                Event::Cover(g, rgba, w, h) => {
                    self.covers.insert(g.clone(), ctx.load_texture(format!("c_{g}"), egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba), TextureOptions::LINEAR));
                }
            }
        }

        if let Some((s_id, b_id, q_id)) = self.tray.as_ref().map(|t| (t.show.clone(), t.bak.clone(), t.quit.clone())) {
            while let Ok(e) = MenuEvent::receiver().try_recv() {
                if e.id == s_id { ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true)); ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false)); ctx.send_viewport_cmd(egui::ViewportCommand::Focus); }
                else if e.id == b_id { let all: Vec<_> = self.found.values().flatten().cloned().collect(); self.start_bak(all, "Tray".into(), ctx); }
                else if e.id == q_id { std::process::exit(0); }
            }
        }

        if self.cfg.auto_backup_mins > 0 && !self.scanning && !self.busy_io && !self.found.is_empty() && self.last_auto.elapsed() >= Duration::from_secs(u64::from(self.cfg.auto_backup_mins) * 60) {
            self.last_auto = Instant::now();
            let all: Vec<_> = self.found.values().flatten().cloned().collect();
            self.start_bak(all, "Auto".into(), ctx);
        }

        self.rest_ok.retain(|_, t| t.elapsed().as_secs_f32() < 3.0);
        if self.wipe_until.map(|t| Instant::now() >= t).unwrap_or(false) { self.wipe_until = None; }

        let p = self.theme.pal();
        let busy = self.scanning || self.busy_io;

        // Верхняя панель окна
        egui::TopBottomPanel::top("top").exact_height(42.0).frame(egui::Frame::NONE.fill(p.side).inner_margin(Margin::symmetric(14, 7)).stroke(Stroke::new(1.0_f32, p.border))).show(ctx, |ui| {
            let drag = ui.interact(ui.max_rect(), egui::Id::new("drag"), Sense::click_and_drag());
            if drag.drag_started_by(egui::PointerButton::Primary) { ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag); }
            if drag.double_clicked() { let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false)); ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max)); }
            ui.horizontal(|ui| {
                ui.add(Image::new(&self.logo).fit_to_exact_size(Vec2::splat(24.0)).corner_radius(CornerRadius::same(6)));
                ui.add_space(6.0);
                ui.label(RichText::new("RELICSAVE").size(13.5).strong().color(p.text));
                ui.label(RichText::new("v0.4.0 • by panikida").size(11.0).color(p.accent));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if win_btn(ui, p, 2, false) {
                        if self.cfg.minimize_to_tray { ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false)); } else { std::process::exit(0); }
                    }
                    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    if win_btn(ui, p, 1, max) { ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max)); }
                    if win_btn(ui, p, 0, false) { ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)); }
                });
            });
        });

        // Боковая панель (индивидуальный hover для каждой кнопки через selectable_label / allocate_rect)
        egui::SidePanel::left("side").resizable(false).exact_width(210.0).frame(egui::Frame::NONE.fill(p.side).inner_margin(Margin::same(14)).stroke(Stroke::new(1.0_f32, p.border))).show(ctx, |ui| {
            let side_w = ui.available_width();
            for (tab, lbl) in [
                (Tab::Games, self.t("Мои игры", "My Games")),
                (Tab::Disk, self.t("Файлы на диске", "Disk Files")),
                (Tab::Backups, self.t("Резервные копии", "Backups")),
                (Tab::Settings, self.t("Настройки", "Settings")),
            ] {
                let act = self.tab == tab;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(side_w, 38.0), Sense::click());
                let hov = resp.hovered();
                let bg = if act { p.card } else if hov { p.hover } else { Color32::TRANSPARENT };
                let border = if act { Stroke::new(1.0_f32, p.accent) } else { Stroke::NONE };
                ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
                ui.painter().rect_stroke(rect, CornerRadius::same(8), border, egui::StrokeKind::Inside);
                ui.painter().text(
                    Pos2::new(rect.min.x + 14.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    lbl,
                    FontId::proportional(14.0),
                    if act { p.accent } else { p.text },
                );
                if resp.clicked() { self.tab = tab; }
                ui.add_space(4.0);
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new(if self.cfg.snow { "❄ Снег" } else { "❄ Выкл" }).size(12.0)).fill(p.card).min_size(Vec2::new(98.0, 30.0))).clicked() {
                    self.cfg.snow = !self.cfg.snow;
                    save_cfg(&self.cfg);
                }
                if ui.add(egui::Button::new(RichText::new(format!("🌐 {}", self.lang.code())).size(12.0)).fill(p.card).min_size(Vec2::new(76.0, 30.0))).clicked() {
                    self.lang = self.lang.toggle();
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new("GitHub").fill(p.card).min_size(Vec2::new(87.0, 30.0))).clicked() { open_url(GITHUB_URL); }
                if ui.add(egui::Button::new(RichText::new("Telegram").color(p.accent)).fill(p.card).min_size(Vec2::new(87.0, 30.0))).clicked() { open_url(TELEGRAM_URL); }
            });

            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                egui::Frame::NONE.fill(p.card).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(CornerRadius::same(9)).inner_margin(Margin::same(10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("relicsave_vault.db").size(12.0).strong().color(p.text));
                    ui.label(RichText::new(fmt_bytes(self.stats.db_size, self.lang)).size(11.0).color(p.muted));
                    ui.add_space(6.0);
                    if ui.add(egui::Button::new(self.t("📂 Папка сейфа", "📂 Vault Folder")).fill(p.hover).min_size(Vec2::new(ui.available_width(), 28.0))).clicked() {
                        open_dir(&self.db);
                    }
                    ui.add_space(4.0);
                    let armed = self.wipe_until.map(|t| Instant::now() < t).unwrap_or(false);
                    if ui.add_enabled(!busy && self.stats.snaps > 0, egui::Button::new(RichText::new(if armed { "⚠ Точно?" } else { self.t("🗑 Очистить", "🗑 Wipe") }).color(if armed { Color32::WHITE } else { RED })).fill(if armed { RED } else { p.hover }).min_size(Vec2::new(ui.available_width(), 28.0))).clicked() {
                        if !armed { self.wipe_until = Some(Instant::now() + Duration::from_secs(4)); }
                        else {
                            self.wipe_until = None;
                            if let Ok(c) = open_db(&self.db) { let _ = c.execute_batch("DELETE FROM snapshot_files; DELETE FROM snapshots; DELETE FROM blobs; VACUUM;"); }
                            self.reload();
                        }
                    }
                });
            });
        });

        egui::TopBottomPanel::bottom("bot").exact_height(28.0).frame(egui::Frame::NONE.fill(p.side).inner_margin(Margin::symmetric(16, 4)).stroke(Stroke::new(1.0_f32, p.border))).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if busy { ui.spinner(); }
                ui.label(RichText::new(&self.status).size(11.5).color(if self.err { RED } else if self.status.starts_with('✓') { GREEN } else { p.muted }));
                if let Some((d, t)) = self.prog { if t > 0 { ui.add(egui::ProgressBar::new(d as f32 / t as f32).desired_width(130.0).fill(p.accent)); } }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("Offline Core • Zstd • {} игр", self.games_total)).size(11.0).color(p.muted));
                });
            });
        });

        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.bg).inner_margin(Margin::same(18))).show(ctx, |ui| match self.tab {
            Tab::Games => self.ui_games(ui, ctx, p, busy),
            Tab::Disk => self.ui_disk(ui, ctx, p, busy),
            Tab::Backups => self.ui_backups(ui, ctx, p, busy),
            Tab::Settings => self.ui_settings(ui, ctx, p),
        });

        if self.add_modal {
            let mut open = true;
            egui::Window::new(self.t("Добавить игру", "Add Game")).open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.label(self.t("Название:", "Title:"));
                ui.add(egui::TextEdit::singleline(&mut self.new_name).desired_width(f32::INFINITY));
                ui.add_space(6.0);
                ui.label(self.t("Папка:", "Folder:"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_dir).desired_width(270.0));
                    if ui.button("...").clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            self.new_dir = d.to_string_lossy().into_owned();
                            if self.new_name.is_empty() { if let Some(n) = d.file_name() { self.new_name = n.to_string_lossy().into_owned(); } }
                        }
                    }
                });
                ui.add_space(10.0);
                if ui.add(egui::Button::new(RichText::new("OK").color(p.accent_fg)).fill(p.accent).min_size(Vec2::new(90.0, 30.0))).clicked() {
                    if !self.new_name.trim().is_empty() && !self.new_dir.trim().is_empty() {
                        self.cfg.custom_games.push(CustomGame { name: self.new_name.trim().into(), folder: self.new_dir.trim().into() });
                        save_cfg(&self.cfg);
                        self.new_name.clear();
                        self.new_dir.clear();
                        self.add_modal = false;
                        self.start_scan(ctx.clone());
                    }
                }
            });
            if !open { self.add_modal = false; }
        }

        if let Some((sid, gname)) = self.confirm_rest.clone() {
            egui::Window::new(self.t("Подтверждение", "Confirm")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                ui.label(format!("{} «{gname}» (#{sid})?", self.t("Восстановить", "Restore")));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("OK").color(p.accent_fg)).fill(p.accent).min_size(Vec2::new(80.0, 28.0))).clicked() {
                        self.confirm_rest = None;
                        self.exec_rest(sid, &gname, ctx);
                    }
                    if ui.add(egui::Button::new(self.t("Отмена", "Cancel")).min_size(Vec2::new(80.0, 28.0))).clicked() { self.confirm_rest = None; }
                });
            });
        }

        if self.cfg.snow {
            let dt = (Instant::now() - self.last_t).as_secs_f32().min(0.1);
            self.last_t = Instant::now();
            let rect = ctx.screen_rect();
            let ptr = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("snow")));
            for f in &mut self.snow {
                f.y_norm = (f.y_norm + f.speed * dt) % 1.02;
                f.phase += dt * 1.5;
                ptr.circle_filled(Pos2::new(f.x_norm * rect.width() + f.phase.sin() * 12.0, f.y_norm * rect.height()), f.radius, Color32::from_rgba_unmultiplied(245, 250, 255, f.alpha));
            }
            ctx.request_repaint();
        }

        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("brd"))).rect_stroke(ctx.screen_rect(), CornerRadius::ZERO, Stroke::new(1.0_f32, p.border), egui::StrokeKind::Inside);
    }
}

impl App {
    fn ui_games(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: Palette, busy: bool) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.t("Мои игры", "My Games")).size(21.0).strong().color(p.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!busy, egui::Button::new(RichText::new(self.t(" + Сохранить всё ", " + Back Up All ")).strong().color(p.accent_fg)).fill(p.accent).min_size(Vec2::new(150.0, 34.0))).clicked() {
                    let all: Vec<_> = self.found.values().flatten().cloned().collect();
                    self.start_bak(all, String::new(), ctx);
                }
                if ui.add_enabled(!busy, egui::Button::new(self.t(" + Своя игра ", " + Custom Game ")).fill(p.card).min_size(Vec2::new(115.0, 34.0))).clicked() {
                    self.add_modal = true;
                }
                if ui.add_enabled(!busy, egui::Button::new(self.t(" 📥 Импорт ", " 📥 Import ")).fill(p.card).min_size(Vec2::new(95.0, 34.0))).clicked() {
                    if let Some(f) = rfd::FileDialog::new().add_filter("RelicSave", &["relic"]).pick_file() {
                        if import_relic(&self.db, &f).is_ok() { self.reload(); self.status = "✓ Импортировано".into(); }
                    }
                }
                if ui.add_enabled(!busy, egui::Button::new(self.t(" Обновить ", " Rescan ")).fill(p.card).min_size(Vec2::new(95.0, 34.0))).clicked() {
                    self.start_scan(ctx.clone());
                }
            });
        });

        ui.add_space(10.0);
        let ratio = if self.stats.raw > 0 && self.stats.raw >= self.stats.comp { (((self.stats.raw - self.stats.comp) as f64 / self.stats.raw as f64) * 100.0).round() as u64 } else { 0 };
        ui.columns(4, |c| {
            for (i, (k, v)) in [
                (self.t("Игр на диске", "Found"), format!("{}", self.found.len())),
                (self.t("Размер сейфа", "Vault"), fmt_bytes(self.stats.db_size, self.lang)),
                (self.t("Сжатие Zstd", "Saved"), format!("{ratio}%")),
                (self.t("Копий в базе", "Backups"), format!("{}", self.stats.snaps)),
            ].into_iter().enumerate() {
                egui::Frame::NONE.fill(p.card).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(CornerRadius::same(self.cfg.corner_radius)).inner_margin(Margin::same(12)).show(&mut c[i], |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(k).size(11.5).color(p.muted));
                    ui.label(RichText::new(v).size(18.0).strong().color(p.text));
                });
            }
        });

        ui.add_space(10.0);
        let hint = self.t("Поиск игры...", "Search game...");
        let only_lbl = self.t("Только сохраненные", "Saved only");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.query).hint_text(hint).desired_width(250.0));
            ui.checkbox(&mut self.saved_only, only_lbl);
        });
        ui.add_space(10.0);

        let mut map: BTreeMap<String, (usize, u64)> = BTreeMap::new();
        for (n, v) in &self.found { map.insert(n.clone(), (v.len(), v.iter().map(|f| f.size).sum())); }
        for s in &self.snaps { map.entry(s.game.clone()).or_insert((0, 0)); }

        let q = self.query.to_lowercase();
        let mut list: Vec<_> = map.into_iter().filter(|(n, _)| q.is_empty() || n.to_lowercase().contains(&q)).map(|(n, (c, sz))| {
            let snap = self.snaps.iter().find(|s| s.game == n).cloned();
            (n, c, sz, snap)
        }).filter(|(_, _, _, s)| !self.saved_only || s.is_some()).collect();

        match self.cfg.sort_mode {
            SortMode::Alphabetical => list.sort_by(|a, b| a.0.cmp(&b.0)),
            SortMode::SavedFirst => list.sort_by(|a, b| b.3.is_some().cmp(&a.3.is_some()).then_with(|| a.0.cmp(&b.0))),
            SortMode::SizeDesc => list.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0))),
        }

        // Вертикальный список аккуратных карточек на всю ширину
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (name, cnt, sz, snap) in list {
                self.req_cover(&name, ctx);
                let ok = self.rest_ok.get(&name).map(|t| t.elapsed().as_secs_f32() < 3.0).unwrap_or(false);
                let fpath = self.found.get(&name).and_then(|v| v.first()).map(|f| f.path.clone());
                let stroke = if snap.is_some() && self.cfg.accent_border { Stroke::new(1.0_f32, p.accent_subtle) } else { Stroke::new(1.0_f32, p.border) };

                egui::Frame::NONE.fill(p.card).stroke(stroke).corner_radius(CornerRadius::same(self.cfg.corner_radius)).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let csize = Vec2::new(112.0, 52.0);
                        if let Some(tex) = self.covers.get(&name) {
                            ui.add(Image::new(tex).fit_to_exact_size(csize).corner_radius(CornerRadius::same(7)));
                        } else {
                            let (r, _) = ui.allocate_exact_size(csize, Sense::hover());
                            ui.painter().rect_filled(r, CornerRadius::same(7), p.hover);
                            let init: String = name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
                            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, init, FontId::proportional(16.0), p.accent);
                        }

                        ui.add_space(12.0);

                        ui.vertical(|ui| {
                            ui.label(RichText::new(&name).size(15.0).strong().color(p.text));
                            let sub = match (&snap, cnt) {
                                (Some(s), c) if c > 0 => format!("Снимок #{} ({}) • На диске: {} файл. ({})", s.id, fmt_ago(s.ts, self.lang), c, fmt_bytes(sz, self.lang)),
                                (Some(s), _) => format!("В сейфе: снимок #{} ({}) • На диске не найдена", s.id, fmt_ago(s.ts, self.lang)),
                                (None, c) => format!("Не сохранено • На диске: {} файл. ({})", c, fmt_bytes(sz, self.lang)),
                            };
                            ui.label(RichText::new(sub).size(12.0).color(p.muted));
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                            if let Some(fp) = fpath {
                                if ui.add(egui::Button::new(" 📂 ").fill(p.hover).corner_radius(CornerRadius::same(7)).min_size(Vec2::new(34.0, 32.0))).on_hover_text(self.t("Открыть папку", "Open Folder")).clicked() {
                                    open_dir(&fp);
                                }
                            }

                            if let Some(s) = &snap {
                                if ui.add_enabled(!busy, egui::Button::new(" 📤 ").fill(p.hover).corner_radius(CornerRadius::same(7)).min_size(Vec2::new(34.0, 32.0))).on_hover_text(self.t("Экспорт .relic", "Export .relic")).clicked() {
                                    if let Some(d) = rfd::FileDialog::new().set_file_name(format!("{name}.relic")).save_file() {
                                        if export_relic(&self.db, s.id, &d).is_ok() { self.status = "✓ Экспортировано".into(); }
                                    }
                                }

                                if ui.add_enabled(!busy, egui::Button::new(RichText::new(if ok { " ✓ Готово " } else { self.t(" Восстановить ", " Restore ") }).size(13.0).strong().color(if ok { Color32::BLACK } else { p.text })).fill(if ok { GREEN } else { p.hover }).corner_radius(CornerRadius::same(7)).min_size(Vec2::new(118.0, 32.0))).clicked() {
                                    if self.cfg.confirm_restore { self.confirm_rest = Some((s.id, name.clone())); } else { self.exec_rest(s.id, &name, ctx); }
                                }
                            }

                            if cnt > 0 {
                                if ui.add_enabled(!busy, egui::Button::new(RichText::new(self.t(" В сейф ", " Back Up ")).size(13.0).strong().color(p.accent_fg)).fill(p.accent).corner_radius(CornerRadius::same(7)).min_size(Vec2::new(92.0, 32.0))).clicked() {
                                    if let Some(sv) = self.found.get(&name).cloned() { self.start_bak(sv, String::new(), ctx); }
                                }
                            }
                        });
                    });
                });
                ui.add_space(8.0);
            }
        });
    }

    fn ui_disk(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: Palette, busy: bool) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.t("Файлы на диске", "Files on Disk")).size(20.0).strong().color(p.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!busy, egui::Button::new(self.t("Пересканировать", "Rescan")).min_size(Vec2::new(120.0, 32.0))).clicked() { self.start_scan(ctx.clone()); }
            });
        });
        ui.add_space(10.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (g, files) in &self.found {
                egui::Frame::NONE.fill(p.card).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(CornerRadius::same(9)).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{g} ({})", files.len())).strong().color(p.accent));
                        if let Some(f) = files.first() { if ui.small_button("📂").clicked() { open_dir(&f.path); } }
                    });
                    for f in files { ui.label(RichText::new(format!("• {} ({})", f.path.display(), fmt_bytes(f.size, self.lang))).size(11.5).color(p.muted)); }
                });
                ui.add_space(6.0);
            }
        });
    }

    fn ui_backups(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: Palette, busy: bool) {
        ui.label(RichText::new(self.t("Резервные копии", "Saved Backups")).size(20.0).strong().color(p.text));
        ui.add_space(10.0);
        let snaps = self.snaps.clone();
        let mut rel = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for s in snaps {
                egui::Frame::NONE.fill(p.card).stroke(Stroke::new(1.0_f32, if s.pinned { p.accent } else { p.border })).corner_radius(CornerRadius::same(9)).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(format!("{}#{} • {}", if s.pinned { "★ " } else { "" }, s.id, s.game)).size(14.0).strong().color(p.text));
                            ui.label(RichText::new(format!("{} • {} файл. • {}", fmt_ago(s.ts, self.lang), s.files, fmt_bytes(s.raw, self.lang))).size(12.0).color(p.muted));
                            if !s.note.is_empty() { ui.label(RichText::new(format!("📝 {}", s.note)).size(12.0).color(p.accent)); }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add_enabled(!busy, egui::Button::new(RichText::new("🗑").color(RED)).min_size(Vec2::new(32.0, 30.0))).clicked() {
                                if let Ok(c) = open_db(&self.db) { let _ = c.execute("DELETE FROM snapshots WHERE id=?1", params![s.id]); }
                                rel = true;
                            }
                            if ui.add(egui::Button::new(if s.pinned { "★" } else { "☆" }).min_size(Vec2::new(32.0, 30.0))).clicked() {
                                if let Ok(c) = open_db(&self.db) { let _ = c.execute("UPDATE snapshots SET pinned=1-pinned WHERE id=?1", params![s.id]); }
                                rel = true;
                            }
                            if ui.add(egui::Button::new("✏").min_size(Vec2::new(32.0, 30.0))).clicked() { self.edit_note = Some((s.id, s.note.clone())); }
                            if ui.add_enabled(!busy, egui::Button::new(self.t("Восстановить", "Restore")).min_size(Vec2::new(105.0, 30.0))).clicked() {
                                if self.cfg.confirm_restore { self.confirm_rest = Some((s.id, s.game.clone())); } else { self.exec_rest(s.id, &s.game, ctx); }
                            }
                        });
                    });
                    if let Some((eid, txt)) = &mut self.edit_note {
                        if *eid == s.id {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(txt).desired_width(300.0));
                                if ui.button("OK").clicked() {
                                    if let Ok(c) = open_db(&self.db) { let _ = c.execute("UPDATE snapshots SET note=?1 WHERE id=?2", params![txt.trim(), s.id]); }
                                    rel = true;
                                }
                            });
                        }
                    }
                    if rel { self.edit_note = None; }
                });
                ui.add_space(6.0);
            }
        });
        if rel { self.reload(); }
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: Palette) {
        let mut ch = false;
        ui.label(RichText::new(self.t("Настройки", "Settings")).size(20.0).strong().color(p.text));
        ui.add_space(10.0);
        let (l_rad, l_acc, l_cov, l_snw, l_snc, l_try, l_bak, l_pre, l_cnf, l_zst, l_aut, l_rot) = (
            self.t("Скругление углов:", "Corner radius:"), self.t("Акцентная рамка у сохраненных", "Accent border on saved"),
            self.t("Подгружать обложки из интернета", "Auto-fetch covers online"), self.t("Анимация снега", "Falling snow"), self.t("Снежинок:", "Snowflakes:"),
            self.t("Сворачивать в трей при закрытии", "Minimize to tray on close"), self.t("Делать .bak копию перед заменой", "Create .bak before overwrite"),
            self.t("Автобэкап перед восстановлением", "Auto-backup before restore"), self.t("Спрашивать подтверждение перед откатом", "Confirm before restore"),
            self.t("Сжатие Zstd (1–9):", "Zstd level (1–9):"), self.t("Автобэкап каждые (мин, 0=выкл):", "Auto-backup mins (0=off):"),
            self.t("Макс. копий на игру (0=без лимита):", "Max backups per game (0=all):"),
        );

        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Frame::NONE.fill(p.card).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    for t in Theme::all() {
                        let sel = self.theme == t;
                        if ui.add(egui::Button::new(RichText::new(t.name()).color(if sel { t.pal().accent_fg } else { p.text })).fill(if sel { t.pal().accent } else { p.hover }).min_size(Vec2::new(110.0, 30.0))).clicked() {
                            self.theme = t;
                            apply_theme(ctx, t.pal());
                        }
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(l_rad);
                    ch |= ui.add(egui::Slider::new(&mut self.cfg.corner_radius, 4..=18)).changed();
                });
                ui.horizontal(|ui| {
                    for (m, lbl) in [(SortMode::SavedFirst, self.t("Сначала сохраненные", "Saved first")), (SortMode::Alphabetical, self.t("По алфавиту", "A–Z")), (SortMode::SizeDesc, self.t("По размеру", "Size"))] {
                        if ui.selectable_value(&mut self.cfg.sort_mode, m, lbl).changed() { ch = true; }
                    }
                });
                ch |= ui.checkbox(&mut self.cfg.accent_border, l_acc).changed();
                ch |= ui.checkbox(&mut self.cfg.auto_covers, l_cov).changed();
                ui.horizontal(|ui| {
                    ch |= ui.checkbox(&mut self.cfg.snow, l_snw).changed();
                    ui.add_space(12.0);
                    ui.label(l_snc);
                    if ui.add(egui::Slider::new(&mut self.cfg.snow_count, 20..=150)).changed() {
                        self.snow = make_snowflakes(self.cfg.snow_count);
                        ch = true;
                    }
                });
            });

            ui.add_space(10.0);
            egui::Frame::NONE.fill(p.card).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ch |= ui.checkbox(&mut self.cfg.minimize_to_tray, l_try).changed();
                ch |= ui.checkbox(&mut self.cfg.make_bak, l_bak).changed();
                ch |= ui.checkbox(&mut self.cfg.backup_before_restore, l_pre).changed();
                ch |= ui.checkbox(&mut self.cfg.confirm_restore, l_cnf).changed();
                ui.horizontal(|ui| { ui.label(l_zst); ch |= ui.add(egui::Slider::new(&mut self.cfg.zstd_level, 1..=9)).changed(); });
                ui.horizontal(|ui| { ui.label(l_aut); ch |= ui.add(egui::Slider::new(&mut self.cfg.auto_backup_mins, 0..=180)).changed(); });
                ui.horizontal(|ui| { ui.label(l_rot); ch |= ui.add(egui::Slider::new(&mut self.cfg.max_snapshots, 0..=20)).changed(); });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.dir_in).desired_width(280.0));
                    if ui.button("...").clicked() { if let Some(d) = rfd::FileDialog::new().pick_folder() { self.dir_in = d.to_string_lossy().into_owned(); } }
                    if ui.button("OK").clicked() { self.cfg.custom_vault_dir = Some(self.dir_in.clone()); self.db = vault_file(&self.cfg); self.reload(); ch = true; }
                    if ui.button("VACUUM").clicked() { if let Ok(c) = open_db(&self.db) { let _ = c.execute_batch("DELETE FROM blobs WHERE sha256 NOT IN (SELECT DISTINCT sha256 FROM snapshot_files); VACUUM;"); } self.reload(); }
                });
            });
        });
        if ch { save_cfg(&self.cfg); }
    }
}

fn apply_theme(ctx: &egui::Context, p: Palette) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.extreme_bg_color = p.side;
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0_f32, p.accent_fg);
    v.widgets.inactive.bg_fill = p.card;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.widgets.hovered.bg_fill = p.hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    ctx.set_visuals(v);
}

fn main() -> eframe::Result<()> {
    let img = image::load_from_memory(LOGO_PNG).expect("logo").into_rgba8();
    let (w, h) = img.dimensions();
    let rgba = img.into_raw();
    let icon = egui::IconData { rgba: rgba.clone(), width: w, height: h };
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("RelicSave").with_decorations(false).with_icon(Arc::new(icon)).with_inner_size([1140.0, 740.0]).with_min_inner_size([880.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native("RelicSave", opts, Box::new(move |cc| Ok(Box::new(App::new(cc, rgba, w, h)))))
}