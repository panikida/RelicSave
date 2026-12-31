// ============================================================================
// RelicSave — оконный менеджер игровых сохранений в едином файле-сейфе
// ============================================================================
//
// Возможности версии:
// - Поддержка двух языков интерфейса: Русский (RU) и English (EN)
// - Кнопки со ссылками на GitHub (panikida) и Telegram (painkida)
// - Кнопка полной очистки сейфа (с подтверждением в 2 клика от случайного нажатия)
// - 4 темы оформления, анимация снега, фоновые потоки с прогресс-баром
// ============================================================================

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context, Result};
use eframe::egui::{
    self, Align, Color32, CornerRadius, Image, Layout, Margin, Pos2, RichText, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use glob::glob;
use rusqlite::{params, Connection};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const LOGO_PNG_BYTES: &[u8] = include_bytes!("../assets/logo.png");
const GITHUB_URL: &str = "https://github.com/panikida";
const TELEGRAM_URL: &str = "https://t.me/painkida";

// ============================================================================
// Локализация (Русский / English)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    Ru,
    En,
}

impl Lang {
    fn code(&self) -> &'static str {
        match self {
            Lang::Ru => "RU",
            Lang::En => "EN",
        }
    }

    fn toggle(&self) -> Self {
        match self {
            Lang::Ru => Lang::En,
            Lang::En => Lang::Ru,
        }
    }
}

// ============================================================================
// Темы оформления интерфейса
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppTheme {
    RelicGold,
    FrostCyan,
    EmeraldMatrix,
    CrimsonObsidian,
}

impl AppTheme {
    fn all() -> [AppTheme; 4] {
        [
            AppTheme::RelicGold,
            AppTheme::FrostCyan,
            AppTheme::EmeraldMatrix,
            AppTheme::CrimsonObsidian,
        ]
    }

    fn label(&self, lang: Lang) -> &'static str {
        match (self, lang) {
            (AppTheme::RelicGold, Lang::Ru) => "Relic Gold (Желтый сейф)",
            (AppTheme::RelicGold, Lang::En) => "Relic Gold (Classic)",
            (AppTheme::FrostCyan, Lang::Ru) => "Frost Cyan (Зимний лед)",
            (AppTheme::FrostCyan, Lang::En) => "Frost Cyan (Winter)",
            (AppTheme::EmeraldMatrix, Lang::Ru) => "Emerald (Изумруд)",
            (AppTheme::EmeraldMatrix, Lang::En) => "Emerald (Matrix)",
            (AppTheme::CrimsonObsidian, Lang::Ru) => "Crimson (Рубин)",
            (AppTheme::CrimsonObsidian, Lang::En) => "Crimson (Obsidian)",
        }
    }

    fn palette(&self) -> ThemePalette {
        match self {
            AppTheme::RelicGold => ThemePalette {
                bg_main: Color32::from_rgb(0x14, 0x14, 0x14),
                bg_sidebar: Color32::from_rgb(0x10, 0x10, 0x12),
                bg_card: Color32::from_rgb(0x1C, 0x1C, 0x1E),
                bg_hover: Color32::from_rgb(0x26, 0x26, 0x2A),
                border: Color32::from_rgb(0x2A, 0x2A, 0x2E),
                accent: Color32::from_rgb(0xF5, 0xC5, 0x18),
                accent_text: Color32::from_rgb(0x14, 0x14, 0x14),
                text_primary: Color32::from_rgb(0xF2, 0xF2, 0xF5),
                text_muted: Color32::from_rgb(0x9A, 0x9A, 0xA2),
            },
            AppTheme::FrostCyan => ThemePalette {
                bg_main: Color32::from_rgb(0x0F, 0x15, 0x1C),
                bg_sidebar: Color32::from_rgb(0x0B, 0x10, 0x16),
                bg_card: Color32::from_rgb(0x16, 0x20, 0x2A),
                bg_hover: Color32::from_rgb(0x1F, 0x2D, 0x3B),
                border: Color32::from_rgb(0x26, 0x36, 0x47),
                accent: Color32::from_rgb(0x38, 0xBD, 0xF8),
                accent_text: Color32::from_rgb(0x0B, 0x10, 0x16),
                text_primary: Color32::from_rgb(0xF0, 0xF7, 0xFF),
                text_muted: Color32::from_rgb(0x8E, 0xA4, 0xBA),
            },
            AppTheme::EmeraldMatrix => ThemePalette {
                bg_main: Color32::from_rgb(0x10, 0x16, 0x13),
                bg_sidebar: Color32::from_rgb(0x0C, 0x11, 0x0E),
                bg_card: Color32::from_rgb(0x17, 0x21, 0x1C),
                bg_hover: Color32::from_rgb(0x20, 0x2E, 0x27),
                border: Color32::from_rgb(0x27, 0x38, 0x30),
                accent: Color32::from_rgb(0x10, 0xB9, 0x81),
                accent_text: Color32::from_rgb(0x0C, 0x11, 0x0E),
                text_primary: Color32::from_rgb(0xEC, 0xFD, 0xF5),
                text_muted: Color32::from_rgb(0x8B, 0xA8, 0x9A),
            },
            AppTheme::CrimsonObsidian => ThemePalette {
                bg_main: Color32::from_rgb(0x17, 0x11, 0x13),
                bg_sidebar: Color32::from_rgb(0x12, 0x0D, 0x0E),
                bg_card: Color32::from_rgb(0x21, 0x18, 0x1B),
                bg_hover: Color32::from_rgb(0x2E, 0x21, 0x25),
                border: Color32::from_rgb(0x3A, 0x29, 0x2E),
                accent: Color32::from_rgb(0xF4, 0x3F, 0x5E),
                accent_text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                text_primary: Color32::from_rgb(0xFF, 0xF1, 0xF2),
                text_muted: Color32::from_rgb(0xAD, 0x92, 0x97),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ThemePalette {
    bg_main: Color32,
    bg_sidebar: Color32,
    bg_card: Color32,
    bg_hover: Color32,
    border: Color32,
    accent: Color32,
    accent_text: Color32,
    text_primary: Color32,
    text_muted: Color32,
}

const STATUS_GREEN: Color32 = Color32::from_rgb(0x34, 0xC7, 0x59);
const STATUS_RED: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);

// ============================================================================
// Снежинки (анимация поверх интерфейса)
// ============================================================================

#[derive(Debug, Clone)]
struct Snowflake {
    x_norm: f32,
    y_norm: f32,
    speed: f32,
    radius: f32,
    sway_phase: f32,
    alpha: u8,
}

fn generate_snowflakes(count: usize) -> Vec<Snowflake> {
    let mut seed: u64 = 0x2027_0101_CAFE_BABE;
    let mut next_f32 = || -> f32 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((seed >> 32) as u32 as f32) / (u32::MAX as f32)
    };

    (0..count)
        .map(|_| Snowflake {
            x_norm: next_f32(),
            y_norm: next_f32(),
            speed: 0.04 + next_f32() * 0.09,
            radius: 1.4 + next_f32() * 2.4,
            sway_phase: next_f32() * std::f32::consts::TAU,
            alpha: (110.0 + next_f32() * 125.0) as u8,
        })
        .collect()
}

// ============================================================================
// Модели манифеста и данных хранилища
// ============================================================================

#[derive(Debug, Deserialize)]
struct GameEntry {
    #[serde(default)]
    files: HashMap<String, FileRule>,
}

#[derive(Debug, Deserialize)]
struct FileRule {
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Debug, Clone)]
struct DiscoveredSave {
    game_name: String,
    original_path: PathBuf,
    size_bytes: u64,
}

#[derive(Debug, Clone)]
struct SnapshotSummary {
    id: i64,
    game_name: String,
    created_at: i64,
    file_count: usize,
    raw_bytes: u64,
}

#[derive(Debug, Clone, Default)]
struct VaultStats {
    total_snapshots: usize,
    unique_blobs: usize,
    raw_total_bytes: u64,
    stored_compressed_bytes: u64,
    vault_file_bytes: u64,
    last_backup_ts: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Vault,
    Scan,
    History,
    Settings,
}

enum WorkerEvent {
    ScanFinished {
        discovered: BTreeMap<String, Vec<DiscoveredSave>>,
        external_manifest_loaded: bool,
        manifest_games_count: usize,
        error: Option<String>,
    },
    TaskProgress {
        done: usize,
        total: usize,
        current_game: String,
    },
    BackupFinished {
        result: Result<(usize, usize), String>,
    },
    RestoreFinished {
        game_name: String,
        snapshot_id: i64,
        result: Result<usize, String>,
    },
}

// ============================================================================
// Встроенный базовый манифест (используется, если рядом нет manifest.yaml)
// ============================================================================

const DEFAULT_MANIFEST_YAML: &str = r#"
"Cyberpunk 2077":
  files:
    "<home>/Saved Games/CD Projekt Red/Cyberpunk 2077/*":
      tags: ["save"]
"The Witcher 3: Wild Hunt":
  files:
    "<winDocuments>/The Witcher 3/gamesaves/*":
      tags: ["save"]
"Elden Ring":
  files:
    "<winAppData>/EldenRing/*/*.sl2":
      tags: ["save"]
"Baldur's Gate 3":
  files:
    "<winLocalAppData>/Larian Studios/Baldur's Gate 3/PlayerProfiles/Public/Savegames/Story/*/*":
      tags: ["save"]
"Hades II":
  files:
    "<home>/Saved Games/Hades II/*":
      tags: ["save"]
"Terraria":
  files:
    "<winDocuments>/My Games/Terraria/Players/*":
      tags: ["save"]
    "<winDocuments>/My Games/Terraria/Worlds/*":
      tags: ["save"]
"#;

// ============================================================================
// Загрузка логотипа (однократное декодирование в памяти)
// ============================================================================

struct DecodedLogo {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

fn decode_logo_once() -> DecodedLogo {
    let img = image::load_from_memory(LOGO_PNG_BYTES)
        .expect("Failed to decode assets/logo.png")
        .into_rgba8();
    let (width, height) = img.dimensions();
    DecodedLogo {
        rgba: img.into_raw(),
        width,
        height,
    }
}

impl DecodedLogo {
    fn to_icon_data(&self) -> egui::IconData {
        egui::IconData {
            rgba: self.rgba.clone(),
            width: self.width,
            height: self.height,
        }
    }

    fn to_texture(&self, ctx: &egui::Context) -> TextureHandle {
        let size = [self.width as usize, self.height as usize];
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &self.rgba);
        ctx.load_texture("relicsave_logo", color_image, TextureOptions::LINEAR)
    }
}

// ============================================================================
// Быстрое сканирование диска и работа с SQLite + Zstd
// ============================================================================

struct SystemDirs {
    home: String,
    roaming: String,
    local: String,
    local_low: String,
    documents: String,
}

impl SystemDirs {
    fn detect() -> Self {
        let home = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .to_string_lossy()
            .into_owned();
        let roaming = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from(&home))
            .to_string_lossy()
            .into_owned();
        let local = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from(&home))
            .to_string_lossy()
            .into_owned();
        let local_low = Path::new(&home)
            .join("AppData")
            .join("LocalLow")
            .to_string_lossy()
            .into_owned();
        let documents = dirs::document_dir()
            .unwrap_or_else(|| Path::new(&home).join("Documents"))
            .to_string_lossy()
            .into_owned();

        Self {
            home,
            roaming,
            local,
            local_low,
            documents,
        }
    }

    fn resolve(&self, pattern: &str) -> String {
        let mut resolved = pattern
            .replace("<home>", &self.home)
            .replace("<winAppData>", &self.roaming)
            .replace("<winLocalAppData>", &self.local)
            .replace("<winLocalAppDataLow>", &self.local_low)
            .replace("<winDocuments>", &self.documents)
            .replace("<xdgData>", &self.local)
            .replace("<xdgConfig>", &self.roaming);

        if cfg!(windows) {
            resolved = resolved.replace('/', "\\");
        } else {
            resolved = resolved.replace('\\', "/");
        }
        resolved
    }
}

fn static_prefix_exists(resolved_path: &str) -> bool {
    if resolved_path.contains('<') {
        return false;
    }

    let wildcard_idx = resolved_path.find(['*', '?', '[']);
    let prefix = match wildcard_idx {
        Some(idx) => {
            let cut = &resolved_path[..idx];
            match cut.rfind(['\\', '/']) {
                Some(sep) => &cut[..sep],
                None => return true,
            }
        }
        None => resolved_path,
    };

    if prefix.is_empty() {
        return true;
    }

    Path::new(prefix).exists()
}

fn load_manifest(path: &Path) -> Result<(HashMap<String, GameEntry>, bool)> {
    if path.exists() {
        let content = fs::read_to_string(path)
            .with_context(|| format!("Cannot read {}", path.display()))?;
        let parsed: HashMap<String, GameEntry> =
            serde_yaml::from_str(&content).context("YAML syntax error in manifest.yaml")?;
        Ok((parsed, true))
    } else {
        let parsed: HashMap<String, GameEntry> =
            serde_yaml::from_str(DEFAULT_MANIFEST_YAML).context("Built-in manifest error")?;
        Ok((parsed, false))
    }
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_files_recursive(&path, out);
            } else if path.is_file() {
                out.push(path);
            }
        }
    }
}

fn scan_disk(manifest: &HashMap<String, GameEntry>) -> BTreeMap<String, Vec<DiscoveredSave>> {
    let mut grouped: BTreeMap<String, Vec<DiscoveredSave>> = BTreeMap::new();
    let sys_dirs = SystemDirs::detect();

    for (game_name, entry) in manifest {
        for (raw_pattern, rule) in &entry.files {
            if !rule.tags.is_empty() && !rule.tags.iter().any(|t| t == "save") {
                continue;
            }

            let resolved = sys_dirs.resolve(raw_pattern);

            if !static_prefix_exists(&resolved) {
                continue;
            }

            if let Ok(paths) = glob(&resolved) {
                for path in paths.flatten() {
                    if path.is_file() {
                        if let Ok(meta) = fs::metadata(&path) {
                            grouped
                                .entry(game_name.clone())
                                .or_default()
                                .push(DiscoveredSave {
                                    game_name: game_name.clone(),
                                    original_path: path,
                                    size_bytes: meta.len(),
                                });
                        }
                    } else if path.is_dir() {
                        let mut nested = Vec::new();
                        collect_files_recursive(&path, &mut nested);
                        for file_path in nested {
                            if let Ok(meta) = fs::metadata(&file_path) {
                                grouped
                                    .entry(game_name.clone())
                                    .or_default()
                                    .push(DiscoveredSave {
                                        game_name: game_name.clone(),
                                        original_path: file_path,
                                        size_bytes: meta.len(),
                                    });
                            }
                        }
                    }
                }
            }
        }
    }

    grouped
}

fn open_vault(vault_path: &Path) -> Result<Connection> {
    let conn = Connection::open(vault_path)
        .with_context(|| format!("Cannot open vault file: {}", vault_path.display()))?;

    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;

        CREATE TABLE IF NOT EXISTS blobs (
            sha256 TEXT PRIMARY KEY,
            raw_size INTEGER NOT NULL,
            compressed_size INTEGER NOT NULL,
            data BLOB NOT NULL
        );

        CREATE TABLE IF NOT EXISTS snapshots (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            game_name TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS snapshot_files (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            snapshot_id INTEGER NOT NULL,
            original_path TEXT NOT NULL,
            sha256 TEXT NOT NULL,
            FOREIGN KEY (snapshot_id) REFERENCES snapshots(id) ON DELETE CASCADE,
            FOREIGN KEY (sha256) REFERENCES blobs(sha256)
        );
        ",
    )?;

    Ok(conn)
}

fn read_and_hash_file(path: &Path) -> Result<(Vec<u8>, String)> {
    let mut file = fs::File::open(path)
        .with_context(|| format!("Locked or unreadable file: {}", path.display()))?;
    let cap = file.metadata().map(|m| m.len() as usize).unwrap_or(0);
    let mut buf = Vec::with_capacity(cap);
    file.read_to_end(&mut buf)?;

    let mut hasher = Sha256::new();
    hasher.update(&buf);
    let hash = format!("{:x}", hasher.finalize());
    Ok((buf, hash))
}

fn backup_saves_to_vault(
    vault_path: &Path,
    saves: &[DiscoveredSave],
    zstd_level: i32,
    tx_events: &Sender<WorkerEvent>,
    ctx: &egui::Context,
) -> Result<(usize, usize)> {
    if saves.is_empty() {
        return Ok((0, 0));
    }

    let total_files = saves.len();
    let mut by_game: BTreeMap<String, Vec<&DiscoveredSave>> = BTreeMap::new();
    for s in saves {
        by_game.entry(s.game_name.clone()).or_default().push(s);
    }

    let mut conn = open_vault(vault_path)?;
    let tx = conn.transaction()?;
    let ts = now_unix();
    let mut games_backed_up = 0usize;
    let mut files_backed_up = 0usize;

    {
        let mut insert_snap =
            tx.prepare("INSERT INTO snapshots (game_name, created_at) VALUES (?1, ?2)")?;
        let mut check_blob =
            tx.prepare("SELECT EXISTS(SELECT 1 FROM blobs WHERE sha256 = ?1)")?;
        let mut insert_blob = tx.prepare(
            "INSERT INTO blobs (sha256, raw_size, compressed_size, data) VALUES (?1, ?2, ?3, ?4)",
        )?;
        let mut insert_snap_file = tx.prepare(
            "INSERT INTO snapshot_files (snapshot_id, original_path, sha256) VALUES (?1, ?2, ?3)",
        )?;

        for (game_name, items) in by_game {
            insert_snap.execute(params![&game_name, ts])?;
            let snapshot_id = tx.last_insert_rowid();

            for item in items {
                let (raw_bytes, hash) = read_and_hash_file(&item.original_path)?;
                let raw_len = raw_bytes.len() as i64;

                let exists: bool = check_blob.query_row(params![&hash], |row| row.get(0))?;

                if !exists {
                    let compressed = zstd::stream::encode_all(raw_bytes.as_slice(), zstd_level)
                        .context("Zstd compression failed")?;
                    let comp_len = compressed.len() as i64;
                    insert_blob.execute(params![&hash, raw_len, comp_len, compressed])?;
                }

                insert_snap_file.execute(params![
                    snapshot_id,
                    item.original_path.to_string_lossy().as_ref(),
                    &hash
                ])?;

                files_backed_up += 1;
                if files_backed_up == 1
                    || files_backed_up.is_multiple_of(15)
                    || files_backed_up == total_files
                {
                    let _ = tx_events.send(WorkerEvent::TaskProgress {
                        done: files_backed_up,
                        total: total_files,
                        current_game: game_name.clone(),
                    });
                    ctx.request_repaint();
                }
            }
            games_backed_up += 1;
        }
    }

    tx.commit()?;
    Ok((games_backed_up, files_backed_up))
}

fn restore_snapshot_from_vault(
    vault_path: &Path,
    snapshot_id: i64,
    make_bak: bool,
) -> Result<usize> {
    let conn = open_vault(vault_path)?;
    let mut stmt = conn.prepare(
        "
        SELECT sf.original_path, b.data
        FROM snapshot_files sf
        JOIN blobs b ON b.sha256 = sf.sha256
        WHERE sf.snapshot_id = ?1
        ",
    )?;

    let rows = stmt.query_map(params![snapshot_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
    })?;

    let mut restored = 0usize;
    for row in rows {
        let (path_str, compressed_data) = row?;
        let raw_data = zstd::stream::decode_all(compressed_data.as_slice())
            .context("Zstd decompression failed")?;

        let target = PathBuf::from(&path_str);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }

        if make_bak && target.exists() {
            let bak = PathBuf::from(format!("{}.bak", path_str));
            let _ = fs::copy(&target, &bak);
        }

        fs::write(&target, &raw_data)?;
        restored += 1;
    }

    Ok(restored)
}

fn delete_snapshot_by_id(vault_path: &Path, snapshot_id: i64) -> Result<()> {
    let conn = open_vault(vault_path)?;
    conn.execute("DELETE FROM snapshots WHERE id = ?1", params![snapshot_id])?;
    conn.execute(
        "DELETE FROM blobs WHERE sha256 NOT IN (SELECT DISTINCT sha256 FROM snapshot_files)",
        [],
    )?;
    Ok(())
}

fn delete_snapshots_for_game(vault_path: &Path, game_name: &str) -> Result<usize> {
    let conn = open_vault(vault_path)?;
    let deleted = conn.execute(
        "DELETE FROM snapshots WHERE game_name = ?1",
        params![game_name],
    )?;
    conn.execute(
        "DELETE FROM blobs WHERE sha256 NOT IN (SELECT DISTINCT sha256 FROM snapshot_files)",
        [],
    )?;
    Ok(deleted)
}

/// Полная очистка всего содержимого сейфа (все снимки и все файлы) + сжатие БД
fn wipe_entire_vault(vault_path: &Path) -> Result<()> {
    let conn = open_vault(vault_path)?;
    conn.execute_batch(
        "
        DELETE FROM snapshot_files;
        DELETE FROM snapshots;
        DELETE FROM blobs;
        DELETE FROM sqlite_sequence WHERE name IN ('snapshots', 'snapshot_files');
        PRAGMA wal_checkpoint(TRUNCATE);
        VACUUM;
        ",
    )?;
    Ok(())
}

fn vacuum_vault(vault_path: &Path) -> Result<()> {
    let conn = open_vault(vault_path)?;
    conn.execute_batch(
        "
        DELETE FROM blobs WHERE sha256 NOT IN (SELECT DISTINCT sha256 FROM snapshot_files);
        PRAGMA wal_checkpoint(TRUNCATE);
        VACUUM;
        ",
    )?;
    Ok(())
}

fn load_vault_state(vault_path: &Path) -> Result<(Vec<SnapshotSummary>, VaultStats)> {
    let conn = open_vault(vault_path)?;

    let mut stmt = conn.prepare(
        "
        SELECT
            s.id,
            s.game_name,
            s.created_at,
            COUNT(sf.id) AS file_cnt,
            COALESCE(SUM(b.raw_size), 0) AS total_raw
        FROM snapshots s
        LEFT JOIN snapshot_files sf ON sf.snapshot_id = s.id
        LEFT JOIN blobs b ON b.sha256 = sf.sha256
        GROUP BY s.id
        ORDER BY s.created_at DESC, s.id DESC
        ",
    )?;

    let snapshots: Vec<SnapshotSummary> = stmt
        .query_map([], |row| {
            Ok(SnapshotSummary {
                id: row.get(0)?,
                game_name: row.get(1)?,
                created_at: row.get(2)?,
                file_count: row.get::<_, i64>(3)? as usize,
                raw_bytes: row.get::<_, i64>(4)? as u64,
            })
        })?
        .filter_map(|r| r.ok())
        .collect();

    let (unique_blobs, raw_total_bytes, stored_compressed_bytes): (i64, i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(raw_size), 0), COALESCE(SUM(compressed_size), 0) FROM blobs",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;

    let vault_file_bytes = fs::metadata(vault_path).map(|m| m.len()).unwrap_or(0);
    let last_backup_ts = snapshots.first().map(|s| s.created_at);

    let stats = VaultStats {
        total_snapshots: snapshots.len(),
        unique_blobs: unique_blobs as usize,
        raw_total_bytes: raw_total_bytes as u64,
        stored_compressed_bytes: stored_compressed_bytes as u64,
        vault_file_bytes,
        last_backup_ts,
    };

    Ok((snapshots, stats))
}

fn open_folder_in_explorer(path: &Path) {
    let target = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };

    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("explorer").arg(target).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("xdg-open").arg(target).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(target).spawn();
    }
}

fn open_external_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn format_bytes(bytes: u64, lang: Lang) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    match lang {
        Lang::Ru => {
            if b >= GB {
                format!("{:.2} ГБ", b / GB)
            } else if b >= MB {
                format!("{:.1} МБ", b / MB)
            } else if b >= KB {
                format!("{:.0} КБ", b / KB)
            } else {
                format!("{} Б", bytes)
            }
        }
        Lang::En => {
            if b >= GB {
                format!("{:.2} GB", b / GB)
            } else if b >= MB {
                format!("{:.1} MB", b / MB)
            } else if b >= KB {
                format!("{:.0} KB", b / KB)
            } else {
                format!("{} B", bytes)
            }
        }
    }
}

fn format_relative_time(ts: i64, lang: Lang) -> String {
    let now = now_unix();
    let diff = (now - ts).max(0);
    match lang {
        Lang::Ru => {
            if diff < 60 {
                "только что".to_string()
            } else if diff < 3600 {
                format!("{} мин. назад", diff / 60)
            } else if diff < 86400 {
                format!("{} ч. назад", diff / 3600)
            } else {
                format!("{} дн. назад", diff / 86400)
            }
        }
        Lang::En => {
            if diff < 60 {
                "just now".to_string()
            } else if diff < 3600 {
                format!("{}m ago", diff / 60)
            } else if diff < 86400 {
                format!("{}h ago", diff / 3600)
            } else {
                format!("{}d ago", diff / 86400)
            }
        }
    }
}

// ============================================================================
// Графическое приложение RelicSave на eframe / egui
// ============================================================================

struct RelicSaveApp {
    logo_texture: TextureHandle,
    vault_path: PathBuf,
    manifest_path: PathBuf,
    external_manifest_loaded: bool,
    manifest_games_count: usize,

    lang: Lang,
    current_theme: AppTheme,
    snow_enabled: bool,
    snow_count: usize,
    snowflakes: Vec<Snowflake>,
    last_frame_time: Instant,

    confirm_wipe_until: Option<Instant>,

    is_scanning: bool,
    is_busy_io: bool,
    task_progress: Option<(usize, usize)>,
    worker_tx: Sender<WorkerEvent>,
    worker_rx: Receiver<WorkerEvent>,

    active_tab: ActiveTab,
    search_query: String,
    only_saved_filter: bool,
    zstd_level: i32,
    create_bak_on_restore: bool,

    recent_restored_games: HashMap<String, Instant>,
    recent_restored_snaps: HashMap<i64, Instant>,

    discovered: BTreeMap<String, Vec<DiscoveredSave>>,
    snapshots: Vec<SnapshotSummary>,
    stats: VaultStats,

    status_text: String,
    status_is_error: bool,
}

impl RelicSaveApp {
    fn new(cc: &eframe::CreationContext<'_>, decoded_logo: &DecodedLogo) -> Self {
        let initial_theme = AppTheme::RelicGold;
        apply_relicsave_theme(&cc.egui_ctx, initial_theme.palette());
        let logo_texture = decoded_logo.to_texture(&cc.egui_ctx);

        let (worker_tx, worker_rx) = mpsc::channel();
        let vault_path = PathBuf::from("relicsave_vault.db");
        let manifest_path = PathBuf::from("manifest.yaml");

        let snow_count = 75;
        let mut app = Self {
            logo_texture,
            vault_path,
            manifest_path,
            external_manifest_loaded: false,
            manifest_games_count: 0,
            lang: Lang::Ru,
            current_theme: initial_theme,
            snow_enabled: true,
            snow_count,
            snowflakes: generate_snowflakes(snow_count),
            last_frame_time: Instant::now(),
            confirm_wipe_until: None,
            is_scanning: false,
            is_busy_io: false,
            task_progress: None,
            worker_tx,
            worker_rx,
            active_tab: ActiveTab::Vault,
            search_query: String::new(),
            only_saved_filter: false,
            zstd_level: 3,
            create_bak_on_restore: true,
            recent_restored_games: HashMap::new(),
            recent_restored_snaps: HashMap::new(),
            discovered: BTreeMap::new(),
            snapshots: Vec::new(),
            stats: VaultStats::default(),
            status_text: "Запуск сканирования в фоне...".to_string(),
            status_is_error: false,
        };

        app.reload_vault_only();
        app.start_background_scan(cc.egui_ctx.clone());
        app
    }

    fn t(&self, ru: &'static str, en: &'static str) -> &'static str {
        match self.lang {
            Lang::Ru => ru,
            Lang::En => en,
        }
    }

    fn palette(&self) -> ThemePalette {
        self.current_theme.palette()
    }

    fn switch_theme(&mut self, ctx: &egui::Context, new_theme: AppTheme) {
        self.current_theme = new_theme;
        apply_relicsave_theme(ctx, new_theme.palette());
    }

    fn is_busy(&self) -> bool {
        self.is_scanning || self.is_busy_io
    }

    fn set_status(&mut self, msg: impl Into<String>, is_error: bool) {
        self.status_text = msg.into();
        self.status_is_error = is_error;
    }

    fn reload_vault_only(&mut self) {
        match load_vault_state(&self.vault_path) {
            Ok((snaps, stats)) => {
                self.snapshots = snaps;
                self.stats = stats;
            }
            Err(e) => {
                let msg = match self.lang {
                    Lang::Ru => format!("Ошибка чтения сейфа: {e}"),
                    Lang::En => format!("Vault read error: {e}"),
                };
                self.set_status(msg, true);
            }
        }
    }

    fn start_background_scan(&mut self, ctx: egui::Context) {
        if self.is_busy() {
            return;
        }
        self.is_scanning = true;
        self.task_progress = None;
        self.set_status(
            self.t("Сканирование диска в фоне...", "Scanning disk in background..."),
            false,
        );

        let manifest_path = self.manifest_path.clone();
        let tx = self.worker_tx.clone();

        thread::spawn(move || {
            let event = match load_manifest(&manifest_path) {
                Ok((manifest, is_external)) => {
                    let count = manifest.len();
                    let discovered = scan_disk(&manifest);
                    WorkerEvent::ScanFinished {
                        discovered,
                        external_manifest_loaded: is_external,
                        manifest_games_count: count,
                        error: None,
                    }
                }
                Err(e) => WorkerEvent::ScanFinished {
                    discovered: BTreeMap::new(),
                    external_manifest_loaded: false,
                    manifest_games_count: 0,
                    error: Some(format!("Manifest error: {e}")),
                },
            };

            let _ = tx.send(event);
            ctx.request_repaint();
        });
    }

    fn poll_worker_events(&mut self) {
        while let Ok(event) = self.worker_rx.try_recv() {
            match event {
                WorkerEvent::ScanFinished {
                    discovered,
                    external_manifest_loaded,
                    manifest_games_count,
                    error,
                } => {
                    self.is_scanning = false;
                    if let Some(err) = error {
                        self.set_status(err, true);
                    } else {
                        self.external_manifest_loaded = external_manifest_loaded;
                        self.manifest_games_count = manifest_games_count;
                        self.discovered = discovered;
                        let msg = match self.lang {
                            Lang::Ru => format!(
                                "Готов к работе • Найдено игр на диске: {}",
                                self.discovered.len()
                            ),
                            Lang::En => format!(
                                "Ready • Games detected on disk: {}",
                                self.discovered.len()
                            ),
                        };
                        self.set_status(msg, false);
                    }
                }
                WorkerEvent::TaskProgress {
                    done,
                    total,
                    current_game,
                } => {
                    self.task_progress = Some((done, total));
                    let msg = match self.lang {
                        Lang::Ru => format!(
                            "Упаковка в сейф: {done} из {total} файл. ({current_game})..."
                        ),
                        Lang::En => format!("Packing into vault: {done}/{total} files ({current_game})..."),
                    };
                    self.set_status(msg, false);
                }
                WorkerEvent::BackupFinished { result } => {
                    self.is_busy_io = false;
                    self.task_progress = None;
                    match result {
                        Ok((games, files)) => {
                            self.reload_vault_only();
                            let msg = match self.lang {
                                Lang::Ru => format!(
                                    "Готово • Сохранено игр: {games}, файлов упаковано в сейф: {files}"
                                ),
                                Lang::En => format!(
                                    "Done • Games backed up: {games}, files packed into vault: {files}"
                                ),
                            };
                            self.set_status(msg, false);
                        }
                        Err(err) => self.set_status(format!("Backup error: {err}"), true),
                    }
                }
                WorkerEvent::RestoreFinished {
                    game_name,
                    snapshot_id,
                    result,
                } => {
                    self.is_busy_io = false;
                    self.task_progress = None;
                    match result {
                        Ok(count) => {
                            self.reload_vault_only();
                            self.recent_restored_games
                                .insert(game_name.clone(), Instant::now());
                            self.recent_restored_snaps
                                .insert(snapshot_id, Instant::now());
                            let msg = match self.lang {
                                Lang::Ru => format!(
                                    "✓ Восстановлено файлов для «{game_name}»: {count} (снимок #{snapshot_id})"
                                ),
                                Lang::En => format!(
                                    "✓ Restored {count} files for «{game_name}» (snapshot #{snapshot_id})"
                                ),
                            };
                            self.set_status(msg, false);
                        }
                        Err(err) => self.set_status(format!("Restore error: {err}"), true),
                    }
                }
            }
        }
    }

    fn start_backup_saves(&mut self, saves: Vec<DiscoveredSave>, ctx: egui::Context) {
        if self.is_busy() {
            return;
        }
        if saves.is_empty() {
            self.set_status(
                self.t(
                    "На диске не найдено сохранений для копирования",
                    "No save files found on disk to back up",
                ),
                false,
            );
            return;
        }

        self.is_busy_io = true;
        self.task_progress = Some((0, saves.len()));
        let msg = match self.lang {
            Lang::Ru => format!("Подготовка упаковки {} файл. в сейф...", saves.len()),
            Lang::En => format!("Preparing to pack {} files into vault...", saves.len()),
        };
        self.set_status(msg, false);

        let vault_path = self.vault_path.clone();
        let zstd_level = self.zstd_level;
        let tx = self.worker_tx.clone();

        thread::spawn(move || {
            let res = backup_saves_to_vault(&vault_path, &saves, zstd_level, &tx, &ctx)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerEvent::BackupFinished { result: res });
            ctx.request_repaint();
        });
    }

    fn run_backup_all(&mut self, ctx: &egui::Context) {
        let all_saves: Vec<DiscoveredSave> = self
            .discovered
            .values()
            .flat_map(|v| v.iter().cloned())
            .collect();
        self.start_backup_saves(all_saves, ctx.clone());
    }

    fn run_backup_game(&mut self, game_name: &str, ctx: &egui::Context) {
        let Some(saves) = self.discovered.get(game_name).cloned() else {
            return;
        };
        self.start_backup_saves(saves, ctx.clone());
    }

    fn run_restore_snapshot(&mut self, snapshot_id: i64, game_name: &str, ctx: &egui::Context) {
        if self.is_busy() {
            return;
        }

        self.is_busy_io = true;
        let msg = match self.lang {
            Lang::Ru => format!("Восстановление «{game_name}» (снимок #{snapshot_id})..."),
            Lang::En => format!("Restoring «{game_name}» (snapshot #{snapshot_id})..."),
        };
        self.set_status(msg, false);

        let vault_path = self.vault_path.clone();
        let make_bak = self.create_bak_on_restore;
        let game = game_name.to_string();
        let tx = self.worker_tx.clone();
        let ctx_clone = ctx.clone();

        thread::spawn(move || {
            let res = restore_snapshot_from_vault(&vault_path, snapshot_id, make_bak)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerEvent::RestoreFinished {
                game_name: game,
                snapshot_id,
                result: res,
            });
            ctx_clone.request_repaint();
        });
    }

    fn handle_wipe_all_click(&mut self) {
        if self.is_busy() {
            return;
        }
        let is_armed = self
            .confirm_wipe_until
            .map(|t| Instant::now() < t)
            .unwrap_or(false);

        if !is_armed {
            self.confirm_wipe_until = Some(Instant::now() + std::time::Duration::from_secs(4));
            self.set_status(
                self.t(
                    "Нажмите «Подтвердить удаление» еще раз в течение 4 сек., чтобы очистить весь сейф",
                    "Click «Confirm Wipe» again within 4s to delete everything from vault",
                ),
                true,
            );
        } else {
            self.confirm_wipe_until = None;
            match wipe_entire_vault(&self.vault_path) {
                Ok(_) => {
                    self.reload_vault_only();
                    self.set_status(
                        self.t(
                            "✓ Сейф полностью очищен — все снимки и файлы удалены",
                            "✓ Vault completely wiped — all snapshots and blobs deleted",
                        ),
                        false,
                    );
                }
                Err(e) => self.set_status(format!("Wipe error: {e}"), true),
            }
        }
    }

    fn latest_snapshot_for(&self, game_name: &str) -> Option<&SnapshotSummary> {
        self.snapshots.iter().find(|s| s.game_name == game_name)
    }

    fn is_game_recently_restored(&self, game_name: &str) -> bool {
        self.recent_restored_games
            .get(game_name)
            .map(|t| t.elapsed().as_secs_f32() < 3.5)
            .unwrap_or(false)
    }

    fn is_snap_recently_restored(&self, snap_id: i64) -> bool {
        self.recent_restored_snaps
            .get(&snap_id)
            .map(|t| t.elapsed().as_secs_f32() < 3.5)
            .unwrap_or(false)
    }

    fn update_and_draw_snow(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let dt = (now - self.last_frame_time).as_secs_f32().min(0.1);
        self.last_frame_time = now;

        if !self.snow_enabled {
            return;
        }

        let rect = ctx.screen_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("snow_overlay"),
        ));

        for flake in &mut self.snowflakes {
            flake.y_norm += flake.speed * dt;
            if flake.y_norm > 1.02 {
                flake.y_norm = -0.02;
            }
            flake.sway_phase += dt * 1.6;

            let x = flake.x_norm * rect.width() + flake.sway_phase.sin() * 14.0;
            let y = flake.y_norm * rect.height();
            painter.circle_filled(
                Pos2::new(x, y),
                flake.radius,
                Color32::from_rgba_unmultiplied(245, 250, 255, flake.alpha),
            );
        }

        ctx.request_repaint();
    }
}

impl eframe::App for RelicSaveApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker_events();
        let p = self.palette();

        if !self.recent_restored_games.is_empty()
            || !self.recent_restored_snaps.is_empty()
            || self.confirm_wipe_until.is_some()
        {
            self.recent_restored_games
                .retain(|_, t| t.elapsed().as_secs_f32() < 3.5);
            self.recent_restored_snaps
                .retain(|_, t| t.elapsed().as_secs_f32() < 3.5);
            if let Some(t) = self.confirm_wipe_until {
                if Instant::now() >= t {
                    self.confirm_wipe_until = None;
                }
            }
            ctx.request_repaint();
        }

        // --------------------------------------------------------------------
        // Левая боковая панель
        // --------------------------------------------------------------------
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(225.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.bg_sidebar)
                    .inner_margin(Margin::same(16))
                    .stroke(Stroke::new(1.0_f32, p.border)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        Image::new(&self.logo_texture)
                            .fit_to_exact_size(Vec2::splat(38.0))
                            .corner_radius(CornerRadius::same(8)),
                    );

                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("RelicSave")
                                .size(17.5)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.label(
                            RichText::new("v0.3.0 • by panikida")
                                .size(11.0)
                                .color(p.text_muted),
                        );
                    });
                });

                ui.add_space(20.0);

                let nav_items = [
                    (ActiveTab::Vault, self.t("Сейф (Vault)", "Vault")),
                    (ActiveTab::Scan, self.t("Поиск на диске", "Disk Scanner")),
                    (ActiveTab::History, self.t("История снимков", "Snapshots")),
                    (ActiveTab::Settings, self.t("Настройки и темы", "Settings & Themes")),
                ];

                for (tab, label) in nav_items {
                    let is_active = self.active_tab == tab;
                    let fill = if is_active {
                        p.bg_card
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = if is_active {
                        Stroke::new(1.0_f32, p.border)
                    } else {
                        Stroke::NONE
                    };

                    let response = egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if is_active {
                                    let (bar, _) = ui.allocate_exact_size(
                                        Vec2::new(3.0, 14.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        bar,
                                        CornerRadius::same(2),
                                        p.accent,
                                    );
                                }
                                let text_color = if is_active {
                                    p.accent
                                } else {
                                    p.text_primary
                                };
                                ui.label(RichText::new(label).size(13.5).color(text_color));
                            });
                        })
                        .response
                        .interact(egui::Sense::click());

                    if response.clicked() {
                        self.active_tab = tab;
                    }
                    ui.add_space(4.0);
                }

                ui.add_space(10.0);

                // Ряд быстрых переключателей: Снег + Язык (RU/EN)
                ui.horizontal(|ui| {
                    let snow_label = if self.snow_enabled {
                        self.t("❄ Снег", "❄ Snow")
                    } else {
                        self.t("❄ Выкл", "❄ Off")
                    };
                    let snow_btn = egui::Button::new(
                        RichText::new(snow_label).size(12.0).color(if self.snow_enabled {
                            p.accent
                        } else {
                            p.text_muted
                        }),
                    )
                    .fill(p.bg_card)
                    .stroke(Stroke::new(
                        1.0_f32,
                        if self.snow_enabled { p.accent } else { p.border },
                    ))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(112.0, 30.0));

                    if ui.add(snow_btn).clicked() {
                        self.snow_enabled = !self.snow_enabled;
                    }

                    let lang_btn = egui::Button::new(
                        RichText::new(format!("🌐 {}", self.lang.code()))
                            .size(12.0)
                            .strong()
                            .color(p.text_primary),
                    )
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(72.0, 30.0));

                    if ui
                        .add(lang_btn)
                        .on_hover_text("Switch language / Сменить язык (RU / EN)")
                        .clicked()
                    {
                        self.lang = self.lang.toggle();
                    }
                });

                ui.add_space(8.0);

                // Кнопки со ссылками на GitHub и Telegram автора
                ui.horizontal(|ui| {
                    let gh_btn = egui::Button::new(
                        RichText::new("GitHub")
                            .size(12.0)
                            .strong()
                            .color(p.text_primary),
                    )
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(92.0, 30.0));

                    if ui
                        .add(gh_btn)
                        .on_hover_text(GITHUB_URL)
                        .clicked()
                    {
                        open_external_url(GITHUB_URL);
                    }

                    let tg_btn = egui::Button::new(
                        RichText::new("Telegram")
                            .size(12.0)
                            .strong()
                            .color(p.accent),
                    )
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(92.0, 30.0));

                    if ui
                        .add(tg_btn)
                        .on_hover_text(TELEGRAM_URL)
                        .clicked()
                    {
                        open_external_url(TELEGRAM_URL);
                    }
                });

                // Нижняя карточка файла сейфа + кнопка полной очистки
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    egui::Frame::NONE
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (dot, _) =
                                    ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                                ui.painter().circle_filled(dot.center(), 4.0, STATUS_GREEN);
                                ui.label(
                                    RichText::new("relicsave_vault.db")
                                        .size(11.5)
                                        .strong()
                                        .color(p.text_primary),
                                );
                            });
                            ui.label(
                                RichText::new(format!(
                                    "{}: {}",
                                    self.t("Размер", "Size"),
                                    format_bytes(self.stats.vault_file_bytes, self.lang)
                                ))
                                .size(11.0)
                                .color(p.text_muted),
                            );
                            ui.add_space(6.0);

                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(self.t("📂 Папка сейфа", "📂 Vault Folder"))
                                            .size(11.5)
                                            .color(p.text_primary),
                                    )
                                    .fill(p.bg_hover)
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(Vec2::new(ui.available_width(), 24.0)),
                                )
                                .clicked()
                            {
                                let dir =
                                    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                                open_folder_in_explorer(&dir);
                            }

                            ui.add_space(4.0);

                            let is_armed = self
                                .confirm_wipe_until
                                .map(|t| Instant::now() < t)
                                .unwrap_or(false);

                            let (wipe_text, wipe_fill, wipe_color) = if is_armed {
                                (
                                    self.t("⚠ Подтвердить удаление!", "⚠ Confirm Wipe!"),
                                    STATUS_RED,
                                    Color32::WHITE,
                                )
                            } else {
                                (
                                    self.t("🗑 Очистить весь сейф", "🗑 Wipe Entire Vault"),
                                    p.bg_hover,
                                    STATUS_RED,
                                )
                            };

                            let wipe_btn = egui::Button::new(
                                RichText::new(wipe_text)
                                    .size(11.5)
                                    .strong()
                                    .color(wipe_color),
                            )
                            .fill(wipe_fill)
                            .stroke(Stroke::new(1.0_f32, STATUS_RED))
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(ui.available_width(), 25.0));

                            if ui
                                .add_enabled(
                                    !self.is_busy() && self.stats.total_snapshots > 0,
                                    wipe_btn,
                                )
                                .clicked()
                            {
                                self.handle_wipe_all_click();
                            }
                        });
                });
            });

        // --------------------------------------------------------------------
        // Нижняя строка состояния
        // --------------------------------------------------------------------
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(32.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.bg_sidebar)
                    .inner_margin(Margin::symmetric(16, 6))
                    .stroke(Stroke::new(1.0_f32, p.border)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let busy = self.is_busy();
                    if busy {
                        ui.spinner();
                    }

                    let color = if self.status_is_error {
                        STATUS_RED
                    } else if busy {
                        p.accent
                    } else if self.status_text.starts_with('✓') {
                        STATUS_GREEN
                    } else {
                        p.text_muted
                    };
                    ui.label(RichText::new(&self.status_text).size(12.0).color(color));

                    if let Some((done, total)) = self.task_progress {
                        if total > 0 {
                            let frac = (done as f32 / total as f32).clamp(0.0, 1.0);
                            ui.add(
                                egui::ProgressBar::new(frac)
                                    .desired_width(140.0)
                                    .fill(p.accent),
                            );
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let manifest_label = if self.is_scanning {
                            self.t("загрузка базы...", "loading database...").to_string()
                        } else if self.external_manifest_loaded {
                            match self.lang {
                                Lang::Ru => format!("manifest.yaml ({} игр)", self.manifest_games_count),
                                Lang::En => format!("manifest.yaml ({} games)", self.manifest_games_count),
                            }
                        } else {
                            match self.lang {
                                Lang::Ru => format!("Встроенный манифест ({} игр)", self.manifest_games_count),
                                Lang::En => format!("Built-in manifest ({} games)", self.manifest_games_count),
                            }
                        };
                        ui.label(
                            RichText::new(format!("SQLite WAL • Zstd • {manifest_label}"))
                                .size(11.5)
                                .color(p.text_muted),
                        );
                    });
                });
            });

        // --------------------------------------------------------------------
        // Основная рабочая область
        // --------------------------------------------------------------------
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(p.bg_main)
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| match self.active_tab {
                ActiveTab::Vault => self.render_vault_tab(ui, ctx),
                ActiveTab::Scan => self.render_scan_tab(ui, ctx),
                ActiveTab::History => self.render_history_tab(ui, ctx),
                ActiveTab::Settings => self.render_settings_tab(ui, ctx),
            });

        self.update_and_draw_snow(ctx);
    }
}

impl RelicSaveApp {
    fn render_vault_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.is_busy();
        let p = self.palette();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(self.t("Хранилище сохранений", "Game Save Vault"))
                        .size(22.0)
                        .strong()
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new(self.t(
                        "Все чекпоинты упакованы в единый локальный файл-сейф",
                        "All checkpoints packed into a single portable SQLite vault",
                    ))
                    .size(12.5)
                    .color(p.text_muted),
                );
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let save_all_text = if self.is_busy_io {
                    self.t("  Сохранение...  ", "  Backing up...  ")
                } else {
                    self.t("  + Сохранить всё  ", "  + Back Up All  ")
                };
                let backup_btn = egui::Button::new(
                    RichText::new(save_all_text)
                        .size(13.5)
                        .strong()
                        .color(p.accent_text),
                )
                .fill(p.accent)
                .corner_radius(CornerRadius::same(8))
                .min_size(Vec2::new(150.0, 34.0));

                if ui.add_enabled(!busy, backup_btn).clicked() {
                    self.run_backup_all(ctx);
                }

                ui.add_space(6.0);

                let refresh_text = if self.is_scanning {
                    self.t("  Поиск...  ", "  Scanning...  ")
                } else {
                    self.t("  Обновить поиск  ", "  Rescan Disk  ")
                };
                let refresh_btn = egui::Button::new(
                    RichText::new(refresh_text)
                        .size(13.0)
                        .color(p.text_primary),
                )
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(8))
                .min_size(Vec2::new(130.0, 34.0));

                if ui.add_enabled(!busy, refresh_btn).clicked() {
                    self.start_background_scan(ctx.clone());
                }
            });
        });

        ui.add_space(16.0);

        let saved_ratio = if self.stats.raw_total_bytes > 0
            && self.stats.raw_total_bytes >= self.stats.stored_compressed_bytes
        {
            let saved = self.stats.raw_total_bytes - self.stats.stored_compressed_bytes;
            ((saved as f64 / self.stats.raw_total_bytes as f64) * 100.0).round() as u64
        } else {
            0
        };

        let last_backup_label = self
            .stats
            .last_backup_ts
            .map(|ts| format_relative_time(ts, self.lang))
            .unwrap_or_else(|| self.t("пока нет", "none yet").to_string());

        let found_value = if self.is_scanning && self.discovered.is_empty() {
            self.t("поиск...", "scanning...").to_string()
        } else {
            match self.lang {
                Lang::Ru => format!("{} игр", self.discovered.len()),
                Lang::En => format!("{} games", self.discovered.len()),
            }
        };

        let snaps_hint = match self.lang {
            Lang::Ru => format!("{} снимков", self.stats.total_snapshots),
            Lang::En => format!("{} snapshots", self.stats.total_snapshots),
        };
        let blobs_hint = match self.lang {
            Lang::Ru => format!("{} уник. файлов", self.stats.unique_blobs),
            Lang::En => format!("{} unique blobs", self.stats.unique_blobs),
        };

        ui.columns(4, |cols| {
            draw_stat_card(
                &mut cols[0],
                p,
                self.t("Найдено на диске", "Found on Disk"),
                &found_value,
                self.t("готовы к упаковке", "ready to pack"),
            );
            draw_stat_card(
                &mut cols[1],
                p,
                self.t("Размер сейфа", "Vault Size"),
                &format_bytes(self.stats.vault_file_bytes, self.lang),
                &snaps_hint,
            );
            draw_stat_card(
                &mut cols[2],
                p,
                self.t("Экономия места", "Space Saved"),
                &format!("{}% (Zstd)", saved_ratio),
                &blobs_hint,
            );
            draw_stat_card(
                &mut cols[3],
                p,
                self.t("Последний бэкап", "Last Backup"),
                &last_backup_label,
                self.t("SHA-256 проверка", "SHA-256 verified"),
            );
        });

        ui.add_space(16.0);

        let filter_label = self.t("Фильтр:", "Filter:");
        let search_hint = self.t("Введите название игры...", "Search game title...");
        let clear_label = self.t("Сбросить", "Clear");
        let only_saved_label = self.t("Только сохраненные в сейф", "Only saved in vault");

        ui.horizontal(|ui| {
            ui.label(RichText::new(filter_label).size(13.0).color(p.text_muted));
            ui.add(
                egui::TextEdit::singleline(&mut self.search_query)
                    .hint_text(search_hint)
                    .desired_width(240.0),
            );
            if !self.search_query.is_empty() && ui.button(clear_label).clicked() {
                self.search_query.clear();
            }

            ui.add_space(10.0);
            ui.checkbox(&mut self.only_saved_filter, only_saved_label);
        });

        ui.add_space(12.0);

        let mut all_games: BTreeMap<String, (usize, u64)> = BTreeMap::new();
        for (name, files) in &self.discovered {
            let total_size: u64 = files.iter().map(|f| f.size_bytes).sum();
            all_games.insert(name.clone(), (files.len(), total_size));
        }
        for snap in &self.snapshots {
            all_games.entry(snap.game_name.clone()).or_insert((0, 0));
        }

        let query = self.search_query.to_lowercase();
        let filtered_games: Vec<(String, usize, u64)> = all_games
            .into_iter()
            .filter(|(name, _)| query.is_empty() || name.to_lowercase().contains(&query))
            .filter(|(name, _)| {
                !self.only_saved_filter || self.latest_snapshot_for(name).is_some()
            })
            .map(|(name, (cnt, sz))| (name, cnt, sz))
            .collect();

        egui::ScrollArea::vertical().show(ui, |ui| {
            if filtered_games.is_empty() {
                egui::Frame::NONE
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(24))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let title = if self.is_scanning {
                            self.t("Идет сканирование диска...", "Scanning disk...")
                        } else {
                            self.t("Игры не найдены", "No games found")
                        };
                        ui.label(
                            RichText::new(title)
                                .size(15.0)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.label(
                            RichText::new(self.t(
                                "Положите полный manifest.yaml от ludusavi-manifest рядом с программой, чтобы охватить более 19 000 игр.",
                                "Place manifest.yaml from ludusavi-manifest next to the executable to detect 19,000+ games.",
                            ))
                            .size(12.5)
                            .color(p.text_muted),
                        );
                    });
                return;
            }

            for (game_name, disk_files_count, disk_size) in filtered_games {
                let latest_snap = self.latest_snapshot_for(&game_name).cloned();
                let just_restored = self.is_game_recently_restored(&game_name);
                let first_file_path = self
                    .discovered
                    .get(&game_name)
                    .and_then(|v| v.first())
                    .map(|f| f.original_path.clone());

                egui::Frame::NONE
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(&game_name)
                                        .size(14.5)
                                        .strong()
                                        .color(p.text_primary),
                                );

                                let subtitle = match (&latest_snap, disk_files_count, self.lang) {
                                    (Some(snap), cnt, Lang::Ru) if cnt > 0 => format!(
                                        "Последний снимок #{} ({}) • На диске: {} файл. ({})",
                                        snap.id,
                                        format_relative_time(snap.created_at, self.lang),
                                        cnt,
                                        format_bytes(disk_size, self.lang)
                                    ),
                                    (Some(snap), cnt, Lang::En) if cnt > 0 => format!(
                                        "Latest snapshot #{} ({}) • On disk: {} files ({})",
                                        snap.id,
                                        format_relative_time(snap.created_at, self.lang),
                                        cnt,
                                        format_bytes(disk_size, self.lang)
                                    ),
                                    (Some(snap), _, Lang::Ru) => format!(
                                        "В сейфе: снимок #{} ({}) • На диске не обнаружена",
                                        snap.id,
                                        format_relative_time(snap.created_at, self.lang)
                                    ),
                                    (Some(snap), _, Lang::En) => format!(
                                        "In vault: snapshot #{} ({}) • Not on disk",
                                        snap.id,
                                        format_relative_time(snap.created_at, self.lang)
                                    ),
                                    (None, cnt, Lang::Ru) => format!(
                                        "Еще не сохранялась • На диске: {} файл. ({})",
                                        cnt,
                                        format_bytes(disk_size, self.lang)
                                    ),
                                    (None, cnt, Lang::En) => format!(
                                        "Not backed up yet • On disk: {} files ({})",
                                        cnt,
                                        format_bytes(disk_size, self.lang)
                                    ),
                                };
                                ui.label(RichText::new(subtitle).size(12.0).color(p.text_muted));
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if latest_snap.is_some() {
                                    let del_btn = egui::Button::new(
                                        RichText::new(" 🗑 ").size(12.5).color(STATUS_RED),
                                    )
                                    .fill(p.bg_hover)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(7))
                                    .min_size(Vec2::new(32.0, 30.0));

                                    if ui
                                        .add_enabled(!busy, del_btn)
                                        .on_hover_text(self.t(
                                            "Удалить все снимки этой игры из сейфа",
                                            "Delete all snapshots for this game",
                                        ))
                                        .clicked()
                                    {
                                        match delete_snapshots_for_game(&self.vault_path, &game_name)
                                        {
                                            Ok(cnt) => {
                                                self.reload_vault_only();
                                                let msg = match self.lang {
                                                    Lang::Ru => format!(
                                                        "Удалено снимков для «{game_name}»: {cnt}"
                                                    ),
                                                    Lang::En => format!(
                                                        "Deleted {cnt} snapshots for «{game_name}»"
                                                    ),
                                                };
                                                self.set_status(msg, false);
                                            }
                                            Err(e) => self
                                                .set_status(format!("Delete error: {e}"), true),
                                        }
                                    }
                                    ui.add_space(4.0);
                                }

                                if let Some(path) = first_file_path {
                                    let folder_btn = egui::Button::new(
                                        RichText::new(" 📂 ").size(12.5).color(p.text_primary),
                                    )
                                    .fill(p.bg_hover)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(7))
                                    .min_size(Vec2::new(32.0, 30.0));

                                    if ui
                                        .add(folder_btn)
                                        .on_hover_text(self.t(
                                            "Открыть папку сохранений в Проводнике",
                                            "Open save folder in Explorer",
                                        ))
                                        .clicked()
                                    {
                                        open_folder_in_explorer(&path);
                                    }
                                    ui.add_space(4.0);
                                }

                                if let Some(snap) = latest_snap {
                                    let (btn_text, btn_fill, btn_text_color) = if just_restored {
                                        (
                                            self.t(" ✓ Восстановлено ", " ✓ Restored "),
                                            STATUS_GREEN,
                                            Color32::from_rgb(15, 20, 15),
                                        )
                                    } else {
                                        (
                                            self.t(" Восстановить ", " Restore "),
                                            p.bg_hover,
                                            p.text_primary,
                                        )
                                    };

                                    let restore_btn = egui::Button::new(
                                        RichText::new(btn_text)
                                            .size(12.5)
                                            .strong()
                                            .color(btn_text_color),
                                    )
                                    .fill(btn_fill)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(7))
                                    .min_size(Vec2::new(122.0, 30.0));

                                    if ui.add_enabled(!busy, restore_btn).clicked() {
                                        self.run_restore_snapshot(snap.id, &game_name, ctx);
                                    }
                                    ui.add_space(6.0);
                                }

                                if disk_files_count > 0 {
                                    let save_btn = egui::Button::new(
                                        RichText::new(self.t(" В сейф ", " Back Up "))
                                            .size(12.5)
                                            .strong()
                                            .color(p.accent_text),
                                    )
                                    .fill(p.accent)
                                    .corner_radius(CornerRadius::same(7))
                                    .min_size(Vec2::new(82.0, 30.0));

                                    if ui.add_enabled(!busy, save_btn).clicked() {
                                        self.run_backup_game(&game_name, ctx);
                                    }
                                }
                            });
                        });
                    });

                ui.add_space(8.0);
            }
        });
    }

    fn render_scan_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.is_busy();
        let p = self.palette();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(self.t("Обнаруженные файлы на диске", "Detected Files on Disk"))
                    .size(20.0)
                    .strong()
                    .color(p.text_primary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(self.t("Пересканировать", "Rescan")),
                    )
                    .clicked()
                {
                    self.start_background_scan(ctx.clone());
                }
            });
        });
        ui.add_space(12.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            for (game, files) in &self.discovered {
                egui::Frame::NONE
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let header = match self.lang {
                                Lang::Ru => format!("{game} ({} файл.)", files.len()),
                                Lang::En => format!("{game} ({} files)", files.len()),
                            };
                            ui.label(
                                RichText::new(header)
                                    .size(14.0)
                                    .strong()
                                    .color(p.accent),
                            );
                            if let Some(first) = files.first() {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .small_button(self.t("📂 Открыть папку", "📂 Open Folder"))
                                        .clicked()
                                    {
                                        open_folder_in_explorer(&first.original_path);
                                    }
                                });
                            }
                        });
                        ui.add_space(4.0);
                        for f in files {
                            ui.label(
                                RichText::new(format!(
                                    "• {} ({})",
                                    f.original_path.display(),
                                    format_bytes(f.size_bytes, self.lang)
                                ))
                                .size(11.5)
                                .color(p.text_muted),
                            );
                        }
                    });
                ui.add_space(8.0);
            }
        });
    }

    fn render_history_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.is_busy();
        let p = self.palette();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(self.t("История снимков в сейфе", "Vault Snapshot History"))
                        .size(20.0)
                        .strong()
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new(self.t(
                        "Можно откатиться к любому чекпоинту или удалить ненужный снимок",
                        "Roll back to any checkpoint or remove old snapshots",
                    ))
                    .size(12.5)
                    .color(p.text_muted),
                );
            });

            if !self.snapshots.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let is_armed = self
                        .confirm_wipe_until
                        .map(|t| Instant::now() < t)
                        .unwrap_or(false);

                    let (wipe_text, wipe_fill, wipe_color) = if is_armed {
                        (
                            self.t(" ⚠ Точно удалить всё? ", " ⚠ Confirm Wipe All? "),
                            STATUS_RED,
                            Color32::WHITE,
                        )
                    } else {
                        (
                            self.t(" 🗑 Очистить всю историю ", " 🗑 Wipe All History "),
                            p.bg_card,
                            STATUS_RED,
                        )
                    };

                    let btn = egui::Button::new(
                        RichText::new(wipe_text).size(12.5).strong().color(wipe_color),
                    )
                    .fill(wipe_fill)
                    .stroke(Stroke::new(1.0_f32, STATUS_RED))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(165.0, 32.0));

                    if ui.add_enabled(!busy, btn).clicked() {
                        self.handle_wipe_all_click();
                    }
                });
            }
        });
        ui.add_space(12.0);

        let snaps = self.snapshots.clone();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if snaps.is_empty() {
                ui.label(
                    RichText::new(self.t(
                        "В сейфе пока нет ни одного снимка.",
                        "No snapshots stored in vault yet.",
                    ))
                    .size(13.5)
                    .color(p.text_muted),
                );
                return;
            }

            for snap in snaps {
                let just_restored = self.is_snap_recently_restored(snap.id);

                egui::Frame::NONE
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "#{} • {}",
                                        snap.id, snap.game_name
                                    ))
                                    .size(14.0)
                                    .strong()
                                    .color(p.text_primary),
                                );
                                let sub = match self.lang {
                                    Lang::Ru => format!(
                                        "{} • {} файл. • исходный объем {}",
                                        format_relative_time(snap.created_at, self.lang),
                                        snap.file_count,
                                        format_bytes(snap.raw_bytes, self.lang)
                                    ),
                                    Lang::En => format!(
                                        "{} • {} files • raw size {}",
                                        format_relative_time(snap.created_at, self.lang),
                                        snap.file_count,
                                        format_bytes(snap.raw_bytes, self.lang)
                                    ),
                                };
                                ui.label(RichText::new(sub).size(12.0).color(p.text_muted));
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let del_btn = egui::Button::new(
                                    RichText::new(self.t(" 🗑 Удалить ", " 🗑 Delete "))
                                        .size(12.0)
                                        .color(STATUS_RED),
                                )
                                .fill(p.bg_hover)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(7));

                                if ui.add_enabled(!busy, del_btn).clicked() {
                                    match delete_snapshot_by_id(&self.vault_path, snap.id) {
                                        Ok(_) => {
                                            self.reload_vault_only();
                                            let msg = match self.lang {
                                                Lang::Ru => format!(
                                                    "Снимок #{} удален из сейфа",
                                                    snap.id
                                                ),
                                                Lang::En => {
                                                    format!("Snapshot #{} deleted", snap.id)
                                                }
                                            };
                                            self.set_status(msg, false);
                                        }
                                        Err(e) => self
                                            .set_status(format!("Delete error: {e}"), true),
                                    }
                                }

                                ui.add_space(6.0);

                                let (btn_text, btn_fill, btn_color) = if just_restored {
                                    (
                                        self.t(" ✓ Откатили ", " ✓ Restored "),
                                        STATUS_GREEN,
                                        Color32::from_rgb(15, 20, 15),
                                    )
                                } else {
                                    (
                                        self.t(" Откатить сюда ", " Restore Here "),
                                        p.bg_hover,
                                        p.text_primary,
                                    )
                                };

                                let btn = egui::Button::new(
                                    RichText::new(btn_text)
                                        .size(12.5)
                                        .strong()
                                        .color(btn_color),
                                )
                                .fill(btn_fill)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(7));

                                if ui.add_enabled(!busy, btn).clicked() {
                                    self.run_restore_snapshot(snap.id, &snap.game_name, ctx);
                                }
                            });
                        });
                    });
                ui.add_space(6.0);
            }
        });
    }

    fn render_settings_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.palette();

        let title_text = self.t("Настройки и внешний вид", "Settings & Appearance");
        let lang_header = self.t("Язык интерфейса:", "Interface Language:");
        let theme_header = self.t("Тема оформления", "Color Theme");
        let atm_header = self.t("Атмосфера и эффекты", "Atmosphere & Effects");
        let snow_chk_label = self.t("❄ Включить падающий снег в окне", "❄ Enable falling snow");
        let flakes_label = self.t("Снежинок:", "Snowflakes:");
        let backup_header = self.t(
            "Резервное копирование и обслуживание сейфа",
            "Backup & Vault Maintenance",
        );
        let bak_chk_label = self.t(
            "Создавать страховочную .bak копию текущих файлов перед восстановлением",
            "Create safety .bak backup of current files before restoring",
        );
        let zstd_label = self.t(
            "Уровень сжатия Zstd (1 — быстро, 9 — максимально плотно):",
            "Zstd compression level (1 — fastest, 9 — smallest):",
        );
        let vacuum_btn_label = self.t("🧹 Сжать файл сейфа (VACUUM)", "🧹 Compact Vault (VACUUM)");
        let vacuum_done_msg = self.t(
            "Файл сейфа оптимизирован и сжат (VACUUM завершен)",
            "Vault compacted and optimized (VACUUM done)",
        );
        let open_dir_label = self.t("📂 Открыть папку с программой", "📂 Open App Folder");
        let wipe_confirm_label = self.t(
            "⚠ Подтвердить удаление всех данных!",
            "⚠ Confirm Wipe All Data!",
        );
        let wipe_idle_label = self.t("🗑 Удалить всё из сейфа", "🗑 Wipe Everything from Vault");
        let vault_file_label = self.t("Файл хранилища", "Vault file");
        let author_header = self.t("Об авторе • panikida", "About Author • panikida");

        ui.label(
            RichText::new(title_text)
                .size(20.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(12.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            // Блок 1: Внешний вид, язык и темы
            egui::Frame::NONE
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(lang_header)
                                .size(14.5)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.add_space(8.0);
                        for (lang_opt, name) in [(Lang::Ru, "Русский"), (Lang::En, "English")] {
                            let selected = self.lang == lang_opt;
                            let btn = egui::Button::new(
                                RichText::new(format!("  {name}  "))
                                    .size(12.5)
                                    .strong()
                                    .color(if selected { p.accent_text } else { p.text_primary }),
                            )
                            .fill(if selected { p.accent } else { p.bg_hover })
                            .corner_radius(CornerRadius::same(7));
                            if ui.add(btn).clicked() {
                                self.lang = lang_opt;
                            }
                        }
                    });

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(10.0);

                    ui.label(
                        RichText::new(theme_header)
                            .size(15.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(8.0);

                    ui.horizontal_wrapped(|ui| {
                        for theme in AppTheme::all() {
                            let selected = self.current_theme == theme;
                            let pal = theme.palette();
                            let btn = egui::Button::new(
                                RichText::new(format!("  {}  ", theme.label(self.lang)))
                                    .size(12.5)
                                    .strong()
                                    .color(if selected {
                                        pal.accent_text
                                    } else {
                                        p.text_primary
                                    }),
                            )
                            .fill(if selected { pal.accent } else { p.bg_hover })
                            .stroke(Stroke::new(1.5_f32, pal.accent))
                            .corner_radius(CornerRadius::same(8))
                            .min_size(Vec2::new(165.0, 32.0));

                            if ui.add(btn).clicked() {
                                self.switch_theme(ctx, theme);
                            }
                        }
                    });

                    ui.add_space(14.0);
                    ui.separator();
                    ui.add_space(10.0);

                    ui.label(
                        RichText::new(atm_header)
                            .size(15.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.snow_enabled, snow_chk_label);
                        ui.add_space(16.0);
                        ui.label(flakes_label);
                        if ui
                            .add(egui::Slider::new(&mut self.snow_count, 20..=200))
                            .changed()
                        {
                            self.snowflakes = generate_snowflakes(self.snow_count);
                        }
                    });
                });

            ui.add_space(12.0);

            // Блок 2: Параметры резервного копирования и опасная зона очистки
            egui::Frame::NONE
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(backup_header)
                            .size(15.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(8.0);

                    ui.checkbox(&mut self.create_bak_on_restore, bak_chk_label);
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        ui.label(zstd_label);
                        ui.add(egui::Slider::new(&mut self.zstd_level, 1..=9));
                    });

                    ui.add_space(12.0);

                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add(
                                egui::Button::new(vacuum_btn_label)
                                    .fill(p.bg_hover)
                                    .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            match vacuum_vault(&self.vault_path) {
                                Ok(_) => {
                                    self.reload_vault_only();
                                    self.set_status(vacuum_done_msg, false);
                                }
                                Err(e) => self.set_status(format!("VACUUM error: {e}"), true),
                            }
                        }

                        if ui
                            .add(
                                egui::Button::new(open_dir_label)
                                    .fill(p.bg_hover)
                                    .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            let dir =
                                std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                            open_folder_in_explorer(&dir);
                        }

                        let is_armed = self
                            .confirm_wipe_until
                            .map(|t| Instant::now() < t)
                            .unwrap_or(false);

                        let (wipe_text, wipe_fill, wipe_color) = if is_armed {
                            (wipe_confirm_label, STATUS_RED, Color32::WHITE)
                        } else {
                            (wipe_idle_label, p.bg_hover, STATUS_RED)
                        };

                        if ui
                            .add_enabled(
                                !self.is_busy() && self.stats.total_snapshots > 0,
                                egui::Button::new(
                                    RichText::new(wipe_text).strong().color(wipe_color),
                                )
                                .fill(wipe_fill)
                                .stroke(Stroke::new(1.0_f32, STATUS_RED))
                                .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            self.handle_wipe_all_click();
                        }
                    });

                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!(
                            "{}: {} ({})",
                            vault_file_label,
                            self.vault_path.display(),
                            format_bytes(self.stats.vault_file_bytes, self.lang)
                        ))
                        .size(12.0)
                        .color(p.text_muted),
                    );
                });

            ui.add_space(12.0);

            // Блок 3: Об авторе и ссылки
            egui::Frame::NONE
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(author_header)
                            .size(15.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("GitHub • github.com/panikida")
                                        .strong()
                                        .color(p.text_primary),
                                )
                                .fill(p.bg_hover)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            open_external_url(GITHUB_URL);
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Telegram • t.me/painkida")
                                        .strong()
                                        .color(p.accent),
                                )
                                .fill(p.bg_hover)
                                .stroke(Stroke::new(1.0_f32, p.accent))
                                .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            open_external_url(TELEGRAM_URL);
                        }
                    });
                });
        });
    }
}

fn draw_stat_card(
    ui: &mut egui::Ui,
    p: ThemePalette,
    title: &str,
    value: &str,
    hint: &str,
) {
    egui::Frame::NONE
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(11.5).color(p.text_muted));
            ui.add_space(4.0);
            ui.label(
                RichText::new(value)
                    .size(18.0)
                    .strong()
                    .color(p.text_primary),
            );
            ui.add_space(2.0);
            ui.label(RichText::new(hint).size(11.0).color(p.accent));
        });
}

fn apply_relicsave_theme(ctx: &egui::Context, p: ThemePalette) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = p.bg_main;
    visuals.window_fill = p.bg_card;
    visuals.extreme_bg_color = p.bg_sidebar;
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent_text);

    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);

    visuals.widgets.inactive.bg_fill = p.bg_card;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = p.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.bg_hover;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    ctx.set_visuals(visuals);
}

fn main() -> eframe::Result<()> {
    let decoded_logo = decode_logo_once();
    let icon_data = decoded_logo.to_icon_data();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RelicSave")
            .with_icon(Arc::new(icon_data))
            .with_inner_size([1080.0, 700.0])
            .with_min_inner_size([860.0, 540.0]),
        ..Default::default()
    };

    eframe::run_native(
        "RelicSave",
        options,
        Box::new(move |cc| Ok(Box::new(RelicSaveApp::new(cc, &decoded_logo)))),
    )
}