//! Fortnite FPS/«potato textures» модуль.
//!
//! Важно: в Fortnite нет легальных low-res .pak/.ucas «текстур-паков» —
//! изменение игровых ассетов нарушает EULA и ловится EAC. Поэтому «картошка»
//! реализуется через официально поддерживаемые ключи GameUserSettings.ini
//! (sg.TextureQuality, стриминг текстур, отключение High-Res Textures в лаунчере)
//! + безопасные cvars в Engine.ini. Все изменения резервируются.

use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize, Clone)]
pub struct FortniteInfo {
    pub installed: bool,
    pub config_dir: String,
    pub gameuser_ini: bool,
    pub engine_ini: bool,
    pub active_profile: String,
}

#[derive(Serialize, Clone)]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub risk: String,
}

#[derive(Serialize, Clone)]
pub struct SettingRow {
    pub group: String,
    pub key: String,
    pub value: String,
}

#[derive(Serialize, Clone)]
pub struct BackupInfo {
    pub name: String,
    pub files: String,
}

#[derive(Clone, Copy)]
enum FileKind {
    GameUser,
    Engine,
}

struct Edit {
    file: FileKind,
    section: &'static str,
    key: &'static str,
    value: &'static str,
}

fn e(file: FileKind, section: &'static str, key: &'static str, value: &'static str) -> Edit {
    Edit {
        file,
        section,
        key,
        value,
    }
}

const GUS: &str = r"/Script/FortniteGame.FortGameUserSettings";
const SCG: &str = "ScalabilityGroups";
const RHI: &str = "D3DRHIPreference";
const PERF: &str = "PerformanceMode";
const RT: &str = "RayTracing";
const SYS: &str = "SystemSettings";

fn common_low() -> Vec<Edit> {
    vec![
        e(FileKind::GameUser, GUS, "bUseVSync", "False"),
        e(FileKind::GameUser, GUS, "bUseDynamicResolution", "False"),
        e(FileKind::GameUser, GUS, "FrameRateLimit", "0.000000"),
        e(FileKind::GameUser, GUS, "FrontendFrameRateLimit", "60"),
        e(FileKind::GameUser, GUS, "LatencyTweak2", "1"),
        e(FileKind::GameUser, GUS, "bMotionBlur", "False"),
        e(FileKind::GameUser, GUS, "bShowGrass", "False"),
        e(FileKind::GameUser, GUS, "bUseNanite", "False"),
        e(FileKind::GameUser, GUS, "bRayTracing", "False"),
        e(
            FileKind::GameUser,
            GUS,
            "DesiredGlobalIlluminationQuality",
            "0",
        ),
        e(FileKind::GameUser, GUS, "DesiredReflectionQuality", "0"),
        e(
            FileKind::GameUser,
            GUS,
            "PreNaniteGlobalIlluminationQuality",
            "0",
        ),
        e(FileKind::GameUser, GUS, "PreNaniteReflectionQuality", "0"),
        // Отключение загрузки high-res текстур (галочка в Epic Launcher)
        e(
            FileKind::GameUser,
            GUS,
            "AutoDownloadHighResTexturesBehavior",
            "Disabled_Permanent",
        ),
        e(
            FileKind::GameUser,
            GUS,
            "CosmeticStreamingEnabled",
            "CodeSet_Disabled",
        ),
        e(FileKind::GameUser, SCG, "sg.ViewDistanceQuality", "0"),
        e(FileKind::GameUser, SCG, "sg.AntiAliasingQuality", "0"),
        e(FileKind::GameUser, SCG, "sg.ShadowQuality", "0"),
        e(FileKind::GameUser, SCG, "sg.GlobalIlluminationQuality", "0"),
        e(FileKind::GameUser, SCG, "sg.ReflectionQuality", "0"),
        e(FileKind::GameUser, SCG, "sg.PostProcessQuality", "0"),
        e(FileKind::GameUser, SCG, "sg.TextureQuality", "0"),
        e(FileKind::GameUser, SCG, "sg.EffectsQuality", "0"),
        e(FileKind::GameUser, SCG, "sg.FoliageQuality", "0"),
        e(FileKind::GameUser, SCG, "sg.ShadingQuality", "0"),
        e(FileKind::GameUser, SCG, "sg.LandscapeQuality", "0"),
        e(FileKind::GameUser, RT, "r.RayTracing.EnableInGame", "False"),
        // Engine.ini: низкий стриминг текстур ( tf2 UE5 mapping )
        e(FileKind::Engine, SYS, "r.TextureStreaming", "1"),
        e(FileKind::Engine, SYS, "r.Streaming.MipBias", "2.5"),
        e(FileKind::Engine, SYS, "r.Streaming.PoolSize", "200"),
        e(FileKind::Engine, SYS, "r.MaxAnisotropy", "0"),
        e(FileKind::Engine, SYS, "r.MipMapLODBias", "1.0"),
    ]
}

fn profile_edits(id: &str) -> Option<Vec<Edit>> {
    match id {
        "potato" => {
            let mut v = common_low();
            v.extend([
                e(
                    FileKind::GameUser,
                    GUS,
                    "FortAntiAliasingMethod",
                    "Disabled",
                ),
                e(FileKind::GameUser, SCG, "sg.ResolutionQuality", "100"),
                e(FileKind::GameUser, RHI, "PreferredRHI", "dx12"),
                e(FileKind::GameUser, RHI, "PreferredFeatureLevel", "es31"),
                e(FileKind::GameUser, PERF, "MeshQuality", "0"),
            ]);
            Some(v)
        }
        "potato_extreme" => {
            let mut v = common_low();
            v.extend([
                e(
                    FileKind::GameUser,
                    GUS,
                    "FortAntiAliasingMethod",
                    "Disabled",
                ),
                e(FileKind::GameUser, SCG, "sg.ResolutionQuality", "80"),
                e(FileKind::GameUser, RHI, "PreferredRHI", "dx12"),
                e(FileKind::GameUser, RHI, "PreferredFeatureLevel", "es31"),
                e(FileKind::GameUser, PERF, "MeshQuality", "0"),
                e(FileKind::Engine, SYS, "r.Streaming.PoolSize", "100"),
                e(FileKind::Engine, SYS, "r.Streaming.MipBias", "3.0"),
            ]);
            Some(v)
        }
        "performance_dx12" => {
            let mut v = common_low();
            v.extend([
                e(
                    FileKind::GameUser,
                    GUS,
                    "FortAntiAliasingMethod",
                    "Disabled",
                ),
                e(FileKind::GameUser, SCG, "sg.ResolutionQuality", "100"),
                e(FileKind::GameUser, SCG, "sg.ViewDistanceQuality", "2"),
                e(FileKind::GameUser, RHI, "PreferredRHI", "dx12"),
                e(FileKind::GameUser, RHI, "PreferredFeatureLevel", "sm6"),
            ]);
            Some(v)
        }
        "quality" => Some(vec![
            e(FileKind::GameUser, GUS, "bUseVSync", "False"),
            e(FileKind::GameUser, GUS, "FrameRateLimit", "0.000000"),
            e(FileKind::GameUser, GUS, "LatencyTweak2", "1"),
            e(FileKind::GameUser, GUS, "bMotionBlur", "True"),
            e(FileKind::GameUser, GUS, "bShowGrass", "True"),
            e(FileKind::GameUser, GUS, "bUseNanite", "True"),
            e(FileKind::GameUser, GUS, "bRayTracing", "False"),
            e(
                FileKind::GameUser,
                GUS,
                "DesiredGlobalIlluminationQuality",
                "3",
            ),
            e(FileKind::GameUser, GUS, "DesiredReflectionQuality", "3"),
            e(
                FileKind::GameUser,
                GUS,
                "AutoDownloadHighResTexturesBehavior",
                "None",
            ),
            e(
                FileKind::GameUser,
                GUS,
                "CosmeticStreamingEnabled",
                "CodeSet_Enabled",
            ),
            e(FileKind::GameUser, SCG, "sg.ResolutionQuality", "100"),
            e(FileKind::GameUser, SCG, "sg.ViewDistanceQuality", "3"),
            e(FileKind::GameUser, SCG, "sg.AntiAliasingQuality", "3"),
            e(FileKind::GameUser, SCG, "sg.ShadowQuality", "3"),
            e(FileKind::GameUser, SCG, "sg.GlobalIlluminationQuality", "3"),
            e(FileKind::GameUser, SCG, "sg.ReflectionQuality", "3"),
            e(FileKind::GameUser, SCG, "sg.PostProcessQuality", "3"),
            e(FileKind::GameUser, SCG, "sg.TextureQuality", "3"),
            e(FileKind::GameUser, SCG, "sg.EffectsQuality", "3"),
            e(FileKind::GameUser, SCG, "sg.FoliageQuality", "3"),
            e(FileKind::GameUser, SCG, "sg.ShadingQuality", "3"),
            e(FileKind::GameUser, SCG, "sg.LandscapeQuality", "3"),
            e(FileKind::GameUser, RHI, "PreferredRHI", "dx12"),
            e(FileKind::GameUser, RHI, "PreferredFeatureLevel", "sm6"),
            e(FileKind::Engine, SYS, "r.TextureStreaming", "1"),
            e(FileKind::Engine, SYS, "r.Streaming.MipBias", "0"),
            e(FileKind::Engine, SYS, "r.Streaming.PoolSize", "1000"),
            e(FileKind::Engine, SYS, "r.MaxAnisotropy", "8"),
            e(FileKind::Engine, SYS, "r.MipMapLODBias", "0"),
        ]),
        _ => None,
    }
}

pub fn profiles() -> Vec<ProfileInfo> {
    [
        ("potato", "Картошка · Performance", "Максимум FPS: DX12 Performance, все scalable-группы Low, текстуры 0, high-res текстуры выключены, стриминг 200 МБ. Оптимально для слабых GPU.", "safe"),
        ("potato_extreme", "Картошка · Экстремал", "Ещё жёстче: 3D-разрешение 80%, пул текстур 100 МБ, MipBias 3.0. Картинка заметно мыльная, но FPS максимальный.", "moderate"),
        ("performance_dx12", "Performance DX12 (SM6)", "Полный DX12 с современным feature level, но низкие тени/эффекты и дистанция 2 — баланс качества и FPS.", "safe"),
        ("quality", "Качество · DX12", "Высокие настройки и текстуры Epic (3), высокий стриминг-пул, без рейтрейсинга. Для сильных GPU.", "safe"),
    ].iter().map(|(id, name, desc, risk)| ProfileInfo {
        id: id.to_string(), name: name.to_string(), desc: desc.to_string(), risk: risk.to_string(),
    }).collect()
}

// ---------------------------------------------------------------------------
// Пути и INI
// ---------------------------------------------------------------------------

fn config_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let local = match std::env::var_os("LOCALAPPDATA") {
        Some(v) => PathBuf::from(v),
        None => return out,
    };
    let epic = local.join(r"FortniteGame\Saved\Config\WindowsClient");
    if epic.is_dir() {
        out.push(epic);
    }
    // Microsoft Store / Xbox PC: ищем внутри Packages\EpicGames.Fortnite_*
    if let Ok(rd) = fs::read_dir(local.join("Packages")) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.to_lowercase().contains("fortnite") {
                let p = ent
                    .path()
                    .join(r"LocalCache\FortniteGame\Saved\Config\WindowsClient");
                if p.is_dir() {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn config_dir() -> Option<PathBuf> {
    config_dirs().into_iter().next()
}
fn gu_path(dir: &Path) -> PathBuf {
    dir.join("GameUserSettings.ini")
}
fn en_path(dir: &Path) -> PathBuf {
    dir.join("Engine.ini")
}

fn ini_get(path: &Path, section: &str, key: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t
                .trim_matches(['[', ']'])
                .eq_ignore_ascii_case(section.trim_matches(['[', ']']));
        } else if inside {
            if let Some((k, val)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    return Some(val.trim().to_string());
                }
            }
        }
    }
    None
}

fn ini_set(path: &Path, section: &str, key: &str, value: &str) -> Result<(), String> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(|s| s.trim_end().to_string()).collect();
    let mut in_section = false;
    let mut replaced = false;
    for line in &mut lines {
        let t = line.trim();
        if t.starts_with('[') {
            in_section = t
                .trim_matches(['[', ']'])
                .eq_ignore_ascii_case(section.trim_matches(['[', ']']));
            continue;
        }
        if in_section && !replaced {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    *line = format!("{key}={value}");
                    replaced = true;
                }
            }
        }
    }
    if !replaced {
        let mut section_end = None;
        let mut current = false;
        let mut section_found = false;
        for (i, line) in lines.iter().enumerate() {
            let t = line.trim();
            if t.starts_with('[') {
                if current {
                    section_end = Some(i);
                    break;
                }
                current = t
                    .trim_matches(['[', ']'])
                    .eq_ignore_ascii_case(section.trim_matches(['[', ']']));
                if current {
                    section_found = true;
                }
            }
        }
        if let Some(i) = section_end {
            lines.insert(i, format!("{key}={value}"));
        } else if section_found {
            lines.push(format!("{key}={value}"));
        } else {
            if !lines.last().map(|s| s.is_empty()).unwrap_or(true) {
                lines.push(String::new());
            }
            lines.push(format!("[{section}]"));
            lines.push(format!("{key}={value}"));
        }
    }
    while lines.last().map(|s| s.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    fs::write(path, format!("{}\r\n", lines.join("\r\n")))
        .map_err(|e| format!("{}: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// Публичный API
// ---------------------------------------------------------------------------

pub fn detect() -> FortniteInfo {
    let dir = config_dir();
    let gu = dir.as_ref().map(|d| gu_path(d));
    let en = dir.as_ref().map(|d| en_path(d));
    let active = match (&gu, &en) {
        (Some(gu), Some(en)) => {
            let feature = ini_get(gu, RHI, "PreferredFeatureLevel").unwrap_or_default();
            let tex = ini_get(gu, SCG, "sg.TextureQuality").unwrap_or_default();
            let res = ini_get(gu, SCG, "sg.ResolutionQuality").unwrap_or_default();
            let bias = ini_get(en, SYS, "r.Streaming.MipBias").unwrap_or_default();
            match (feature.as_str(), tex.as_str()) {
                ("es31", "0") => {
                    if res == "80" || bias == "3.0" {
                        "potato_extreme"
                    } else {
                        "potato"
                    }
                }
                ("sm6", "0") => "performance_dx12",
                ("sm6", "3") => "quality",
                _ => "custom",
            }
        }
        _ => "unknown",
    };
    FortniteInfo {
        installed: dir.is_some(),
        config_dir: dir
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        gameuser_ini: gu.as_ref().map(|p| p.is_file()).unwrap_or(false),
        engine_ini: en.as_ref().map(|p| p.is_file()).unwrap_or(false),
        active_profile: active.to_string(),
    }
}

pub fn settings() -> Vec<SettingRow> {
    let dir = match config_dir() {
        Some(d) => d,
        None => return vec![],
    };
    let gu = gu_path(&dir);
    let en = en_path(&dir);
    let mut rows = Vec::new();
    for (group, file, section, key) in [
        ("Рендер", 0, RHI, "PreferredRHI"),
        ("Рендер", 0, RHI, "PreferredFeatureLevel"),
        ("Текстуры", 0, SCG, "sg.TextureQuality"),
        ("Текстуры", 1, SYS, "r.Streaming.MipBias"),
        ("Текстуры", 1, SYS, "r.Streaming.PoolSize"),
        ("Текстуры", 1, SYS, "r.MaxAnisotropy"),
        ("Текстуры", 0, GUS, "AutoDownloadHighResTexturesBehavior"),
        ("Графика", 0, SCG, "sg.ResolutionQuality"),
        ("Графика", 0, SCG, "sg.ViewDistanceQuality"),
        ("Графика", 0, SCG, "sg.ShadowQuality"),
        ("Графика", 0, SCG, "sg.GlobalIlluminationQuality"),
        ("Графика", 0, GUS, "bUseVSync"),
        ("Графика", 0, GUS, "FrameRateLimit"),
        ("Графика", 0, GUS, "bMotionBlur"),
        ("Графика", 0, GUS, "FortAntiAliasingMethod"),
        ("Графика", 0, PERF, "MeshQuality"),
    ] {
        let path = if file == 0 { &gu } else { &en };
        if let Some(value) = ini_get(path, section, key) {
            rows.push(SettingRow {
                group: group.to_string(),
                key: key.to_string(),
                value,
            });
        }
    }
    rows
}

fn backup_dir() -> Result<PathBuf, String> {
    let dir = config_dir().ok_or_else(|| "Fortnite не найден".to_string())?;
    let root = dir.join("RustTweakerBackups");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let dest = root.join(format!("backup_{stamp}"));
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    for name in ["GameUserSettings.ini", "Engine.ini", "Scalability.ini"] {
        let src = dir.join(name);
        if src.is_file() {
            fs::copy(&src, dest.join(name)).map_err(|e| format!("копирование {name}: {e}"))?;
        }
    }
    Ok(dest)
}

pub fn apply_profile(id: &str) -> Result<String, String> {
    let edits = profile_edits(id).ok_or_else(|| format!("неизвестный профиль: {id}"))?;
    let dir = config_dir()
        .ok_or_else(|| "Fortnite не найден: нет папки Config\\WindowsClient".to_string())?;
    let backup = backup_dir()?;
    for edit in edits {
        let path = match edit.file {
            FileKind::GameUser => gu_path(&dir),
            FileKind::Engine => en_path(&dir),
        };
        ini_set(&path, edit.section, edit.key, edit.value)?;
    }
    Ok(format!(
        "Профиль «{id}» применён. Копия: {}",
        backup.file_name().unwrap_or_default().to_string_lossy()
    ))
}

pub fn backups() -> Vec<BackupInfo> {
    let dir = match config_dir() {
        Some(d) => d,
        None => return vec![],
    };
    let root = dir.join("RustTweakerBackups");
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(root) {
        for ent in rd.flatten() {
            if !ent.path().is_dir() {
                continue;
            }
            let count = fs::read_dir(ent.path()).map(|d| d.count()).unwrap_or(0);
            out.push(BackupInfo {
                name: ent.file_name().to_string_lossy().to_string(),
                files: format!("{count} файл(ов)"),
            });
        }
    }
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

pub fn restore() -> Result<String, String> {
    let dir = config_dir().ok_or_else(|| "Fortnite не найден".to_string())?;
    let root = dir.join("RustTweakerBackups");
    let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
        .map_err(|e| format!("нет копий: {e}"))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    let last = dirs
        .pop()
        .ok_or_else(|| "нет резервных копий".to_string())?;
    for name in ["GameUserSettings.ini", "Engine.ini", "Scalability.ini"] {
        let src = last.join(name);
        if src.is_file() {
            fs::copy(&src, dir.join(name)).map_err(|e| e.to_string())?;
        }
    }
    Ok(format!(
        "Восстановлено из {}",
        last.file_name().unwrap_or_default().to_string_lossy()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_editor_preserves_and_inserts_keys() {
        let path = std::env::temp_dir().join(format!("rt_ini_test_{}.ini", std::process::id()));
        fs::write(
            &path,
            "[ScalabilityGroups]\r\nsg.TextureQuality=3\r\nsg.ShadowQuality=2\r\n",
        )
        .unwrap();
        ini_set(&path, SCG, "sg.TextureQuality", "0").unwrap();
        assert_eq!(
            ini_get(&path, SCG, "sg.TextureQuality").as_deref(),
            Some("0")
        );
        assert_eq!(
            ini_get(&path, SCG, "sg.ShadowQuality").as_deref(),
            Some("2")
        );
        ini_set(&path, SYS, "r.Streaming.PoolSize", "200").unwrap();
        assert_eq!(
            ini_get(&path, SYS, "r.Streaming.PoolSize").as_deref(),
            Some("200")
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn profiles_cover_potato_and_quality() {
        let all = profiles();
        assert_eq!(all.len(), 4);
        assert!(all.iter().any(|p| p.id == "potato"));
        for id in ["potato", "potato_extreme", "performance_dx12", "quality"] {
            let edits = profile_edits(id).unwrap();
            assert!(
                edits.iter().any(|e| e.key == "sg.TextureQuality"),
                "нет текстур в профиле {id}"
            );
        }
        assert!(profile_edits("potato")
            .unwrap()
            .iter()
            .any(|e| e.key == "AutoDownloadHighResTexturesBehavior"
                && e.value == "Disabled_Permanent"));
    }
}
