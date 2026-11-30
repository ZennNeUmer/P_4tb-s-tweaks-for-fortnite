//! Ядро Windows-твиков: data-driven каталог (~100 твиков).
//! Каждый тик: набор действий (реестр / служба / команда), проверка состояния,
//! уровень риска и флаг перезапуска. Все тики обратимы.

use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::process::Command;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE};
use winreg::{RegKey, HKEY};

const HCU: HKEY = HKEY_CURRENT_USER;
const HLM: HKEY = HKEY_LOCAL_MACHINE;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MM: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const CDM: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const ADV: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

// ---------------------------------------------------------------------------
// Типы значений и действий
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Hive {
    Cu,
    Lm,
}

fn hk(h: Hive) -> HKEY {
    match h {
        Hive::Cu => HCU,
        Hive::Lm => HLM,
    }
}

#[derive(Clone, Copy)]
enum V {
    Dw(u32),
    S(&'static str),
    Absent,
}

#[derive(Clone, Copy)]
enum Action {
    Reg {
        hive: Hive,
        path: &'static str,
        name: &'static str,
        on: V,
        off: V,
    },
    Service {
        name: &'static str,
        on: u32,
        off: u32,
    },
    Custom(fn(bool) -> Result<(), String>),
}

#[derive(Clone)]
enum Check {
    Reg(Hive, &'static str, &'static str, V),
    ServiceDisabled(&'static str),
    Custom(fn() -> Option<bool>),
    All(Vec<Check>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cat {
    Privacy,
    Ui,
    Perf,
    Gaming,
    Network,
    Services,
    Security,
    Advanced,
}

impl Cat {
    pub fn id(self) -> &'static str {
        match self {
            Cat::Privacy => "privacy",
            Cat::Ui => "ui",
            Cat::Perf => "perf",
            Cat::Gaming => "gaming",
            Cat::Network => "network",
            Cat::Services => "services",
            Cat::Security => "security",
            Cat::Advanced => "advanced",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    Safe,
    Moderate,
    Risky,
}

pub struct TweakDef {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub cat: Cat,
    pub risk: Risk,
    pub reboot: bool,
    actions: Vec<Action>,
    check: Check,
}

// ---------------------------------------------------------------------------
// Низкоуровневые помощники
// ---------------------------------------------------------------------------

fn open(h: HKEY, path: &str) -> Result<RegKey, String> {
    RegKey::predef(h)
        .open_subkey_with_flags(path, KEY_READ | KEY_SET_VALUE)
        .map_err(|e| format!("{path}: {e}"))
}

fn create(h: HKEY, path: &str) -> Result<RegKey, String> {
    RegKey::predef(h)
        .create_subkey(path)
        .map(|(k, _)| k)
        .map_err(|e| format!("{path}: {e}"))
}

fn write_v(hive: Hive, path: &str, name: &str, val: V) -> Result<(), String> {
    let h = hk(hive);
    match val {
        V::Absent => {
            if let Ok(k) = open(h, path) {
                let _ = k.delete_value(name);
            }
        }
        V::Dw(v) => create(h, path)?
            .set_value(name, &v)
            .map_err(|e| format!("{path}\\{name}: {e}"))?,
        V::S(v) => create(h, path)?
            .set_value(name, &v)
            .map_err(|e| format!("{path}\\{name}: {e}"))?,
    }
    Ok(())
}

fn read_matches(hive: Hive, path: &str, name: &str, expected: V) -> bool {
    let h = hk(hive);
    let k = match RegKey::predef(h).open_subkey_with_flags(path, KEY_READ) {
        Ok(k) => k,
        Err(_) => return matches!(expected, V::Absent),
    };
    match expected {
        V::Absent => k.get_raw_value(name).is_err(),
        V::Dw(v) => k.get_value::<u32, _>(name).map(|x| x == v).unwrap_or(false),
        V::S(v) => k
            .get_value::<String, _>(name)
            .map(|x| x == v)
            .unwrap_or(false),
    }
}

fn check_ok(c: &Check) -> Option<bool> {
    match c {
        Check::Reg(h, p, n, v) => Some(read_matches(*h, p, n, *v)),
        Check::ServiceDisabled(s) => Some(service_start(s) == Some(4)),
        Check::Custom(f) => f(),
        Check::All(list) => {
            let mut all = true;
            for c in list.iter() {
                match check_ok(c) {
                    Some(false) => return Some(false),
                    None => all = false,
                    _ => {}
                }
            }
            if all {
                Some(true)
            } else {
                None
            }
        }
    }
}

fn service_path(name: &str) -> String {
    format!(r"SYSTEM\CurrentControlSet\Services\{name}")
}
fn service_start(name: &str) -> Option<u32> {
    RegKey::predef(HLM)
        .open_subkey_with_flags(service_path(name), KEY_READ)
        .ok()?
        .get_value("Start")
        .ok()
}
fn service_ctl(name: &str, start: u32) {
    let mode = match start {
        4 => "disabled",
        3 => "demand",
        _ => "auto",
    };
    let _ = Command::new("sc")
        .args(["config", name, "start=", mode])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    if start == 4 {
        let _ = Command::new("sc")
            .args(["stop", name])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    } else {
        let _ = Command::new("sc")
            .args(["start", name])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
}

fn run(prog: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(prog)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("{prog}: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if !err.trim().is_empty() {
            text.push(' ');
            text.push_str(&err);
        }
        if text.trim().is_empty() {
            return Err(format!("{prog} завершился с {:?}", out.status.code()));
        }
    }
    Ok(text)
}

fn delete_tree(h: HKEY, path: &str) {
    if let Ok(k) = RegKey::predef(h).open_subkey_with_flags(path, KEY_READ) {
        let subs: Vec<String> = k.enum_keys().filter_map(|s| s.ok()).collect();
        for s in subs {
            delete_tree(h, &format!("{path}\\{s}"));
        }
    }
    if let Some((parent, name)) = path.rsplit_once('\\') {
        if let Ok(k) = RegKey::predef(h).open_subkey_with_flags(parent, KEY_READ | KEY_SET_VALUE) {
            let _ = k.delete_subkey(name);
        }
    }
}

// ---------------------------------------------------------------------------
// Кастомные тики (команды, динамические пути)
// ---------------------------------------------------------------------------

fn context_menu(enable: bool) -> Result<(), String> {
    const P: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";
    if enable {
        write_v(Hive::Cu, P, "", V::S(""))
    } else {
        delete_tree(
            HCU,
            r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}",
        );
        Ok(())
    }
}
fn context_menu_state() -> Option<bool> {
    const P: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";
    Some(read_matches(Hive::Cu, P, "", V::S("")))
}

fn nagle(enable: bool) -> Result<(), String> {
    const B: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
    let p = RegKey::predef(HLM)
        .open_subkey_with_flags(B, KEY_READ)
        .map_err(|e| format!("{B}: {e}"))?;
    for name in p.enum_keys().filter_map(|s| s.ok()) {
        let path = format!("{B}\\{name}");
        for (n, v) in [
            ("TcpAckFrequency", if enable { V::Dw(1) } else { V::Absent }),
            ("TCPNoDelay", if enable { V::Dw(1) } else { V::Absent }),
            ("TcpDelAckTicks", if enable { V::Dw(0) } else { V::Absent }),
        ] {
            write_v(Hive::Lm, &path, n, v)?;
        }
    }
    Ok(())
}
fn nagle_state() -> Option<bool> {
    const B: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
    let p = RegKey::predef(HLM)
        .open_subkey_with_flags(B, KEY_READ)
        .ok()?;
    let mut found = 0;
    let mut on = 0;
    for name in p.enum_keys().filter_map(|s| s.ok()) {
        found += 1;
        let path = format!("{B}\\{name}");
        if read_matches(Hive::Lm, &path, "TcpAckFrequency", V::Dw(1)) {
            on += 1;
        }
    }
    if found == 0 {
        None
    } else {
        Some(on == found)
    }
}

fn hibernation(enable: bool) -> Result<(), String> {
    run(
        "powercfg",
        if enable {
            &["/h", "off"]
        } else {
            &["/h", "on"]
        },
    )
    .map(|_| ())
}
fn hibernation_state() -> Option<bool> {
    match std::fs::metadata("C:\\hiberfil.sys") {
        Ok(_) => Some(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(true),
        Err(_) => None,
    }
}

fn power_plan(enable: bool) -> Result<(), String> {
    if enable {
        if run(
            "powercfg",
            &["-setactive", "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"],
        )
        .is_err()
        {
            let out = run(
                "powercfg",
                &["-duplicatescheme", "e9a42b02-d5df-448d-aa66-1e5d6d7e5f5f"],
            )?;
            let g = out
                .split_whitespace()
                .find(|t| t.len() == 36 && t.matches('-').count() == 4)
                .ok_or_else(|| format!("не удалось создать схему: {out}"))?;
            run("powercfg", &["-setactive", g])?;
        }
    } else {
        run(
            "powercfg",
            &["-setactive", "381b4222-f694-41f0-9685-ff5bb260df2e"],
        )?;
    }
    Ok(())
}
fn power_plan_state() -> Option<bool> {
    let s = run("powercfg", &["/getactivescheme"]).ok()?;
    Some(s.contains("8c5e7fda") || s.contains("e9a42b02"))
}

fn ultimate_power(enable: bool) -> Result<(), String> {
    if enable {
        let out = run(
            "powercfg",
            &["-duplicatescheme", "e9a42b02-d5df-448d-aa66-1e5d6d7e5f5f"],
        )?;
        let g = out
            .split_whitespace()
            .find(|t| t.len() == 36 && t.matches('-').count() == 4)
            .ok_or_else(|| format!("схема не создана: {out}"))?;
        run("powercfg", &["-setactive", g])?;
    } else {
        run(
            "powercfg",
            &["-setactive", "381b4222-f694-41f0-9685-ff5bb260df2e"],
        )?;
    }
    Ok(())
}

fn last_access(enable: bool) -> Result<(), String> {
    run(
        "fsutil",
        &[
            "behavior",
            "set",
            "disablelastaccess",
            if enable { "1" } else { "0" },
        ],
    )
    .map(|_| ())
}
fn last_access_state() -> Option<bool> {
    let s = run("fsutil", &["behavior", "query", "disablelastaccess"])
        .ok()?
        .to_lowercase();
    let line = s.lines().find(|l| l.contains("disablelastaccess"))?;
    let after = line.split_once('=')?.1.trim();
    Some(after.starts_with('1') || after.starts_with("enabled"))
}

fn eight_dot_three(enable: bool) -> Result<(), String> {
    run(
        "fsutil",
        &[
            "behavior",
            "set",
            "disable8dot3",
            if enable { "1" } else { "2" },
        ],
    )
    .map(|_| ())
}
fn eight_dot_three_state() -> Option<bool> {
    let s = run("fsutil", &["behavior", "query", "disable8dot3"]).ok()?;
    Some(s.contains("=1"))
}

fn onedrive(enable: bool) -> Result<(), String> {
    write_v(
        Hive::Lm,
        r"SOFTWARE\Policies\Microsoft\Windows\OneDrive",
        "DisableFileSyncNGSC",
        if enable { V::Dw(1) } else { V::Absent },
    )?;
    let _ = write_v(
        Hive::Cu,
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        "OneDrive",
        V::Absent,
    );
    Ok(())
}

fn firewall(enable: bool) -> Result<(), String> {
    run(
        "netsh",
        &[
            "advfirewall",
            "set",
            "allprofiles",
            "state",
            if enable { "off" } else { "on" },
        ],
    )
    .map(|_| ())
}
fn firewall_state() -> Option<bool> {
    let s = run("netsh", &["advfirewall", "show", "allprofiles", "state"]).ok()?;
    Some(s.to_lowercase().contains("off"))
}

const COMPAT_TASKS: [&str; 2] = [
    r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser",
    r"\Microsoft\Windows\Application Experience\ProgramDataUpdater",
];

fn compat_tasks(enable: bool) -> Result<(), String> {
    for task in COMPAT_TASKS {
        run(
            "schtasks",
            &[
                "/Change",
                "/TN",
                task,
                if enable { "/Disable" } else { "/Enable" },
            ],
        )?;
    }
    Ok(())
}
fn compat_tasks_state() -> Option<bool> {
    let mut result = true;
    for task in COMPAT_TASKS {
        let s = run("schtasks", &["/Query", "/TN", task, "/FO", "LIST", "/V"])
            .ok()?
            .to_lowercase();
        if s.contains("disabled") || s.contains("отключено") {
            continue;
        }
        if s.contains("enabled") || s.contains("включено") {
            result = false;
            continue;
        }
        return None;
    }
    Some(result)
}

fn hibernate_reduced(enable: bool) -> Result<(), String> {
    run(
        "powercfg",
        &[
            "/hibernate",
            "/type",
            if enable { "reduced" } else { "full" },
        ],
    )
    .map(|_| ())
}

// ---------------------------------------------------------------------------
// Конструкторы каталога
// ---------------------------------------------------------------------------

fn r(hive: Hive, path: &'static str, name: &'static str, on: V, off: V) -> Action {
    Action::Reg {
        hive,
        path,
        name,
        on,
        off,
    }
}
fn cr(hive: Hive, path: &'static str, name: &'static str, v: V) -> Check {
    Check::Reg(hive, path, name, v)
}
#[allow(clippy::too_many_arguments)]
fn def(
    id: &'static str,
    name: &'static str,
    desc: &'static str,
    cat: Cat,
    risk: Risk,
    reboot: bool,
    actions: Vec<Action>,
    check: Check,
) -> TweakDef {
    TweakDef {
        id,
        name,
        desc,
        cat,
        risk,
        reboot,
        actions,
        check,
    }
}

pub fn catalog() -> Vec<TweakDef> {
    let mut v: Vec<TweakDef> = Vec::with_capacity(100);

    // ===================== ПРИВАТНОСТЬ =====================
    v.push(def("telemetry", "Минимальная телеметрия (Basic)",
        "Уровень диагностики 1 (поддерживаемый минимум для Windows 11 клиентских SKU) + отключение служб DiagTrack и dmwappushservice. 0 работает только в Server/Enterprise/Education",
        Cat::Privacy, Risk::Moderate, true, vec![
            r(Hive::Lm, r"SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", V::Dw(1), V::Absent),
            r(Hive::Lm, r"SOFTWARE\Policies\Microsoft\Windows\DataCollection", "DoNotShowFeedbackNotifications", V::Dw(1), V::Absent),
            Action::Service { name: "DiagTrack", on: 4, off: 2 },
            Action::Service { name: "dmwappushservice", on: 4, off: 3 },
        ], Check::All(vec![
            cr(Hive::Lm, r"SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", V::Dw(1)),
            Check::ServiceDisabled("DiagTrack"),
        ])));
    v.push(def(
        "adv_id",
        "Отключить рекламный ID",
        "Запрет персонализированной рекламы на основе идентификатора устройства",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![r(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
            "Enabled",
            V::Dw(0),
            V::Absent,
        )],
        cr(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
            "Enabled",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "activity",
        "Отключить журнал действий",
        "Timeline: активность не публикуется и не выгружается в облако",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\System",
                "EnableActivityFeed",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\System",
                "PublishUserActivities",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\System",
                "UploadUserActivities",
                V::Dw(0),
                V::Absent,
            ),
        ],
        Check::All(vec![
            cr(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\System",
                "EnableActivityFeed",
                V::Dw(0),
            ),
            cr(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\System",
                "PublishUserActivities",
                V::Dw(0),
            ),
        ]),
    ));
    v.push(def(
        "tailored",
        "Отключить персонализированные советы",
        "Диагностические данные не используются для подбора советов и рекламы",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![
            r(
                Hive::Cu,
                r"Software\Policies\Microsoft\Windows\CloudContent",
                "DisableTailoredExperiencesWithDiagnosticData",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\CloudContent",
                "DisableTailoredExperiencesWithDiagnosticData",
                V::Dw(1),
                V::Absent,
            ),
        ],
        cr(
            Hive::Cu,
            r"Software\Policies\Microsoft\Windows\CloudContent",
            "DisableTailoredExperiencesWithDiagnosticData",
            V::Dw(1),
        ),
    ));
    v.push(def(
        "recall_ai",
        "Отключить Recall / Copilot / AI",
        "Блокировка AI-анализа, функций Recall (24H2) и Copilot политиками",
        Cat::Privacy,
        Risk::Safe,
        true,
        vec![
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI",
                "DisableAIDataAnalysis",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI",
                "AllowRecallEnablement",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Software\Policies\Microsoft\Windows\WindowsCopilot",
                "TurnOffWindowsCopilot",
                V::Dw(1),
                V::Absent,
            ),
        ],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI",
            "DisableAIDataAnalysis",
            V::Dw(1),
        ),
    ));
    v.push(def(
        "cortana",
        "Отключить Cortana и веб-поиск",
        "Политики: Cortana, облачный поиск и поиск в интернете через меню Пуск",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\Windows Search",
                "AllowCortana",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\Windows Search",
                "AllowCloudSearch",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\Windows Search",
                "ConnectedSearchUseWeb",
                V::Dw(0),
                V::Absent,
            ),
        ],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\Windows Search",
            "AllowCortana",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "location",
        "Отключить геолокацию системы",
        "Политика DisableLocation запрещает определение местоположения системой",
        Cat::Privacy,
        Risk::Moderate,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors",
            "DisableLocation",
            V::Dw(1),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors",
            "DisableLocation",
            V::Dw(1),
        ),
    ));
    v.push(def(
        "ink",
        "Отключить сбор рукописного ввода",
        "Запрет неявного сбора чернил/текста и персонализации ввода",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\InputPersonalization",
                "RestrictImplicitInkCollection",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\InputPersonalization",
                "RestrictImplicitTextCollection",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\InputPersonalization",
                "AllowInputPersonalization",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Software\Microsoft\InputPersonalization",
                "RestrictImplicitInkCollection",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Software\Microsoft\InputPersonalization",
                "RestrictImplicitTextCollection",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Software\Microsoft\InputPersonalization\TrainedDataStore",
                "HarvestContacts",
                V::Dw(0),
                V::Absent,
            ),
        ],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\InputPersonalization",
            "AllowInputPersonalization",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "wifi_sense",
        "Отключить Wi-Fi Sense",
        "Запрет авто-подключения к хотспотам и «раздачи» сетей контактам",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Microsoft\WcmSvc\wifinetworkmanager\config",
            "AutoConnectAllowedOEM",
            V::Dw(0),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Microsoft\WcmSvc\wifinetworkmanager\config",
            "AutoConnectAllowedOEM",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "start_ads",
        "Убрать рекламу и советы в Пуске",
        "Отключение предложенного контента, подсказок и тихой установки приложений",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![
            r(
                Hive::Cu,
                CDM,
                "SubscribedContent-338388Enabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                CDM,
                "SubscribedContent-338389Enabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                CDM,
                "SubscribedContent-338393Enabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                CDM,
                "SubscribedContent-353694Enabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                CDM,
                "SubscribedContent-353696Enabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                CDM,
                "SystemPaneSuggestionsEnabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                CDM,
                "SilentInstalledAppsEnabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                CDM,
                "PreInstalledAppsEnabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                CDM,
                "OemPreInstalledAppsEnabled",
                V::Dw(0),
                V::Absent,
            ),
        ],
        Check::All(vec![
            cr(Hive::Cu, CDM, "SystemPaneSuggestionsEnabled", V::Dw(0)),
            cr(Hive::Cu, CDM, "SubscribedContent-338388Enabled", V::Dw(0)),
        ]),
    ));
    v.push(def(
        "consumer_features",
        "Отключить рекомендуемые приложения",
        "Политика DisableWindowsConsumerFeatures убирает рекламные приложения в Пуске",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\CloudContent",
            "DisableWindowsConsumerFeatures",
            V::Dw(1),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\CloudContent",
            "DisableWindowsConsumerFeatures",
            V::Dw(1),
        ),
    ));
    v.push(def(
        "app_cam",
        "Запрет доступа приложений к камере",
        "Политика принудительного запрета (2) для всех приложений",
        Cat::Privacy,
        Risk::Moderate,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
            "LetAppsAccessCamera",
            V::Dw(2),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
            "LetAppsAccessCamera",
            V::Dw(2),
        ),
    ));
    v.push(def(
        "app_mic",
        "Запрет доступа приложений к микрофону",
        "Политика принудительного запрета (2) для всех приложений",
        Cat::Privacy,
        Risk::Moderate,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
            "LetAppsAccessMicrophone",
            V::Dw(2),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
            "LetAppsAccessMicrophone",
            V::Dw(2),
        ),
    ));
    v.push(def(
        "app_location",
        "Запрет доступа приложений к геолокации",
        "Политика принудительного запрета (2) для всех приложений",
        Cat::Privacy,
        Risk::Moderate,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
            "LetAppsAccessLocation",
            V::Dw(2),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
            "LetAppsAccessLocation",
            V::Dw(2),
        ),
    ));
    v.push(def(
        "app_account",
        "Запрет доступа к данным учётной записи",
        "Политика принудительного запрета (2) для всех приложений",
        Cat::Privacy,
        Risk::Moderate,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
            "LetAppsAccessAccountInfo",
            V::Dw(2),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
            "LetAppsAccessAccountInfo",
            V::Dw(2),
        ),
    ));
    v.push(def(
        "settings_sync",
        "Отключить синхронизацию настроек",
        "Запрет синхронизации параметров Windows через учётную запись Microsoft",
        Cat::Privacy,
        Risk::Moderate,
        false,
        vec![
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\SettingSync",
                "DisableSettingSync",
                V::Dw(2),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\SettingSync",
                "DisableSettingSyncUserOverride",
                V::Dw(1),
                V::Absent,
            ),
        ],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\SettingSync",
            "DisableSettingSync",
            V::Dw(2),
        ),
    ));
    v.push(def(
        "store_auto_update",
        "Отключить автообновление приложений Store",
        "Политика AutoDownload=2 — обновления только вручную",
        Cat::Privacy,
        Risk::Moderate,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\WindowsStore",
            "AutoDownload",
            V::Dw(2),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\WindowsStore",
            "AutoDownload",
            V::Dw(2),
        ),
    ));
    v.push(def(
        "track_progs",
        "Не запоминать запущенные программы",
        "Start_TrackProgs=0 — список часто используемых приложений не ведётся",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![r(Hive::Cu, ADV, "Start_TrackProgs", V::Dw(0), V::Absent)],
        cr(Hive::Cu, ADV, "Start_TrackProgs", V::Dw(0)),
    ));
    v.push(def(
        "recent_docs",
        "Не запоминать недавние файлы",
        "Отключение журнала недавних файлов и списка последних документов",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![
            r(Hive::Cu, ADV, "Start_TrackDocs", V::Dw(0), V::Absent),
            r(
                Hive::Cu,
                r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer",
                "NoRecentDocsHistory",
                V::Dw(1),
                V::Absent,
            ),
        ],
        cr(Hive::Cu, ADV, "Start_TrackDocs", V::Dw(0)),
    ));
    v.push(def(
        "third_party_suggestions",
        "Убрать сторонние рекомендации",
        "DisableThirdPartySuggestions=1 — нет сторонних приложений в совет Windows",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![r(
            Hive::Cu,
            r"Software\Policies\Microsoft\Windows\CloudContent",
            "DisableThirdPartySuggestions",
            V::Dw(1),
            V::Absent,
        )],
        cr(
            Hive::Cu,
            r"Software\Policies\Microsoft\Windows\CloudContent",
            "DisableThirdPartySuggestions",
            V::Dw(1),
        ),
    ));
    v.push(def(
        "spotlight",
        "Отключить Spotlight и промо-контент",
        "Карусель на экране блокировки, советы в Центре уведомлений и Настройках",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![
            r(
                Hive::Cu,
                r"Software\Policies\Microsoft\Windows\CloudContent",
                "DisableWindowsSpotlightFeatures",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Software\Policies\Microsoft\Windows\CloudContent",
                "DisableWindowsSpotlightOnActionCenter",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Software\Policies\Microsoft\Windows\CloudContent",
                "DisableWindowsSpotlightOnSettings",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Software\Policies\Microsoft\Windows\CloudContent",
                "DisableWindowsSpotlightWindowsWelcomeExperience",
                V::Dw(1),
                V::Absent,
            ),
        ],
        cr(
            Hive::Cu,
            r"Software\Policies\Microsoft\Windows\CloudContent",
            "DisableWindowsSpotlightFeatures",
            V::Dw(1),
        ),
    ));
    v.push(def(
        "soft_landing",
        "Отключить промо после обновлений",
        "DisableSoftLanding / DisableConsumerAccountStateContent / DisableShareAppPromotions",
        Cat::Privacy,
        Risk::Safe,
        false,
        vec![
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\CloudContent",
                "DisableSoftLanding",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\CloudContent",
                "DisableConsumerAccountStateContent",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\CloudContent",
                "DisableShareAppPromotions",
                V::Dw(1),
                V::Absent,
            ),
        ],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\CloudContent",
            "DisableSoftLanding",
            V::Dw(1),
        ),
    ));

    // ===================== ИНТЕРФЕЙС =====================
    v.push(def(
        "context_menu",
        "Классическое контекстное меню",
        "Полное меню «Открыть с помощью» в Windows 11, как в Windows 10",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![Action::Custom(context_menu)],
        Check::Custom(context_menu_state),
    ));
    v.push(def(
        "widgets",
        "Убрать виджеты с панели задач",
        "Кнопка виджетов (погода, новости) скрывается",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![r(Hive::Cu, ADV, "TaskbarDa", V::Dw(0), V::Absent)],
        cr(Hive::Cu, ADV, "TaskbarDa", V::Dw(0)),
    ));
    v.push(def(
        "bing_search",
        "Отключить Bing в поиске Пуска",
        "Поиск не обращается к интернету и не показывает подсказки Bing",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![
            r(
                Hive::Cu,
                r"Software\Microsoft\Windows\CurrentVersion\Search",
                "BingSearchEnabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Software\Policies\Microsoft\Windows\Explorer",
                "DisableSearchBoxSuggestions",
                V::Dw(1),
                V::Absent,
            ),
        ],
        Check::All(vec![
            cr(
                Hive::Cu,
                r"Software\Microsoft\Windows\CurrentVersion\Search",
                "BingSearchEnabled",
                V::Dw(0),
            ),
            cr(
                Hive::Cu,
                r"Software\Policies\Microsoft\Windows\Explorer",
                "DisableSearchBoxSuggestions",
                V::Dw(1),
            ),
        ]),
    ));
    v.push(def(
        "animations",
        "Отключить анимации Windows",
        "Режим «Для наилучшей производительности»: эффекты, тени, анимации меню",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![
            r(
                Hive::Cu,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects",
                "VisualFXSetting",
                V::Dw(2),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Control Panel\Desktop",
                "MenuShowDelay",
                V::S("0"),
                V::S("400"),
            ),
            r(Hive::Cu, ADV, "TaskbarAnimations", V::Dw(0), V::Absent),
            r(Hive::Cu, ADV, "ListviewAlphaSelect", V::Dw(0), V::Absent),
            r(Hive::Cu, ADV, "ListviewShadow", V::Dw(0), V::Absent),
        ],
        cr(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects",
            "VisualFXSetting",
            V::Dw(2),
        ),
    ));
    v.push(def(
        "transparency",
        "Отключить прозрачность",
        "Акрил/эффекты размытия панели и окон — меньше нагрузки на GPU",
        Cat::Ui,
        Risk::Safe,
        false,
        vec![r(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "EnableTransparency",
            V::Dw(0),
            V::Absent,
        )],
        cr(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "EnableTransparency",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "search_box",
        "Скрыть поле поиска на панели",
        "SearchboxTaskbarMode=0 — поиск убран с панели задач",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![r(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\Search",
            "SearchboxTaskbarMode",
            V::Dw(0),
            V::Absent,
        )],
        cr(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\Search",
            "SearchboxTaskbarMode",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "news_feeds",
        "Отключить ленту новостей",
        "Политика EnableFeeds=0 убирает панель новостей/интересов",
        Cat::Ui,
        Risk::Safe,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\Windows Feeds",
            "EnableFeeds",
            V::Dw(0),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\Windows Feeds",
            "EnableFeeds",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "meet_now",
        "Убрать кнопку «Встречи»",
        "TaskbarMn=0 — иконка Meet Now скрыта с панели",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![r(Hive::Cu, ADV, "TaskbarMn", V::Dw(0), V::Absent)],
        cr(Hive::Cu, ADV, "TaskbarMn", V::Dw(0)),
    ));
    v.push(def(
        "taskbar_labels",
        "Не объединять кнопки панели",
        "TaskbarGlomLevel=2 — каждое окно имеет отдельную кнопку",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![r(Hive::Cu, ADV, "TaskbarGlomLevel", V::Dw(2), V::Absent)],
        cr(Hive::Cu, ADV, "TaskbarGlomLevel", V::Dw(2)),
    ));
    v.push(def(
        "thumbnail_delay",
        "Отключить превью окон на панели",
        "ExtendedUIHoverTime=100000000 — миниатюры не всплывают при наведении",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![r(
            Hive::Cu,
            ADV,
            "ExtendedUIHoverTime",
            V::Dw(100_000_000),
            V::Absent,
        )],
        cr(Hive::Cu, ADV, "ExtendedUIHoverTime", V::Dw(100_000_000)),
    ));
    v.push(def(
        "aero_shake",
        "Отключить встряхивание окон",
        "WindowArrangementActive=0 — «тряска» для сворачивания всех окон выключена",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![r(
            Hive::Cu,
            r"Control Panel\Desktop",
            "WindowArrangementActive",
            V::S("0"),
            V::S("1"),
        )],
        cr(
            Hive::Cu,
            r"Control Panel\Desktop",
            "WindowArrangementActive",
            V::S("0"),
        ),
    ));
    v.push(def(
        "snap_assist",
        "Отключить Snap Assist",
        "Win11 не предлагает прикрепить второе окно рядом",
        Cat::Ui,
        Risk::Safe,
        false,
        vec![r(Hive::Cu, ADV, "SnapAssist", V::Dw(0), V::Absent)],
        cr(Hive::Cu, ADV, "SnapAssist", V::Dw(0)),
    ));
    v.push(def(
        "aero_peek",
        "Отключить Aero Peek",
        "Предпросмотр рабочего стола при наведении на кнопку «Показать стол»",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![r(
            Hive::Cu,
            r"Software\Microsoft\Windows\DWM",
            "EnableAeroPeek",
            V::Dw(0),
            V::Absent,
        )],
        cr(
            Hive::Cu,
            r"Software\Microsoft\Windows\DWM",
            "EnableAeroPeek",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "show_extensions",
        "Показывать расширения файлов",
        "HideFileExt=0 — видно настоящие расширения (полезно для безопасности)",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![r(Hive::Cu, ADV, "HideFileExt", V::Dw(0), V::Absent)],
        cr(Hive::Cu, ADV, "HideFileExt", V::Dw(0)),
    ));
    v.push(def(
        "show_hidden",
        "Показывать скрытые файлы",
        "Hidden=1 — скрытые файлы и папки видны в проводнике",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![r(Hive::Cu, ADV, "Hidden", V::Dw(1), V::Absent)],
        cr(Hive::Cu, ADV, "Hidden", V::Dw(1)),
    ));
    v.push(def(
        "quick_access",
        "Отключить «Быстрый доступ»",
        "ShowFrequent/ShowRecent=0 — панель быстрого доступа очищается",
        Cat::Ui,
        Risk::Safe,
        true,
        vec![
            r(Hive::Cu, ADV, "ShowFrequent", V::Dw(0), V::Absent),
            r(Hive::Cu, ADV, "ShowRecent", V::Dw(0), V::Absent),
        ],
        Check::All(vec![
            cr(Hive::Cu, ADV, "ShowFrequent", V::Dw(0)),
            cr(Hive::Cu, ADV, "ShowRecent", V::Dw(0)),
        ]),
    ));
    v.push(def(
        "show_seconds",
        "Секунды в часах панели задач",
        "ShowSecondsInSystemClock=1 — часы показывают секунды (на поддерживаемых сборках)",
        Cat::Ui,
        Risk::Safe,
        false,
        vec![r(
            Hive::Cu,
            ADV,
            "ShowSecondsInSystemClock",
            V::Dw(1),
            V::Absent,
        )],
        cr(Hive::Cu, ADV, "ShowSecondsInSystemClock", V::Dw(1)),
    ));
    v.push(def(
        "dark_theme",
        "Тёмная тема Windows",
        "Приложения и система в тёмной теме (меньше яркости / приятнее глазами)",
        Cat::Ui,
        Risk::Safe,
        false,
        vec![
            r(
                Hive::Cu,
                r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "AppsUseLightTheme",
                V::Dw(0),
                V::Dw(1),
            ),
            r(
                Hive::Cu,
                r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "SystemUsesLightTheme",
                V::Dw(0),
                V::Dw(1),
            ),
        ],
        cr(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "AppsUseLightTheme",
            V::Dw(0),
        ),
    ));

    // ===================== ПРОИЗВОДИТЕЛЬНОСТЬ =====================
    v.push(def(
        "sysmain",
        "Отключить SysMain (Superfetch)",
        "Меньше фоновых операций с диском, особенно на SSD",
        Cat::Perf,
        Risk::Moderate,
        true,
        vec![Action::Service {
            name: "SysMain",
            on: 4,
            off: 2,
        }],
        Check::ServiceDisabled("SysMain"),
    ));
    v.push(def(
        "search_index",
        "Отключить индексацию поиска",
        "Служба WSearch выключается — меньше фонового IO (поиск станет медленнее)",
        Cat::Perf,
        Risk::Moderate,
        true,
        vec![
            Action::Service {
                name: "WSearch",
                on: 4,
                off: 2,
            },
            r(
                Hive::Lm,
                r"SYSTEM\CurrentControlSet\Services\WSearch",
                "DelayedAutostart",
                V::Dw(0),
                V::Dw(1),
            ),
        ],
        Check::ServiceDisabled("WSearch"),
    ));
    v.push(def(
        "fast_startup",
        "Отключить быстрый запуск",
        "HiberbootEnabled=0 — корректные выключения и стабильнее драйверы",
        Cat::Perf,
        Risk::Safe,
        true,
        vec![r(
            Hive::Lm,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
            "HiberbootEnabled",
            V::Dw(0),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
            "HiberbootEnabled",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "hibernation",
        "Отключить гибернацию",
        "powercfg /h off — освобождает гигабайты, занятые hiberfil.sys",
        Cat::Perf,
        Risk::Safe,
        false,
        vec![Action::Custom(hibernation)],
        Check::Custom(hibernation_state),
    ));
    v.push(def(
        "power_plan",
        "План «Высокая производительность»",
        "Активация схемы High Performance (или Ultimate, если первой нет)",
        Cat::Perf,
        Risk::Safe,
        false,
        vec![Action::Custom(power_plan)],
        Check::Custom(power_plan_state),
    ));
    v.push(def(
        "ultimate_power",
        "План «Максимальная производительность»",
        "Схема Ultimate Performance (скрытая) — максимум частот процессора",
        Cat::Perf,
        Risk::Moderate,
        false,
        vec![Action::Custom(ultimate_power)],
        Check::Custom(power_plan_state),
    ));
    v.push(def(
        "delivery_opt",
        "Отключить Delivery Optimization",
        "Windows Update не раздаёт обновления по P2P другим компьютерам",
        Cat::Perf,
        Risk::Safe,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization\Config",
            "DODownloadMode",
            V::Dw(0),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization\Config",
            "DODownloadMode",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "edge_bg",
        "Убрать фоновые процессы Edge",
        "Политики отключают Startup Boost и фоновый режим браузера",
        Cat::Perf,
        Risk::Safe,
        true,
        vec![
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Edge",
                "StartupBoostEnabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Edge",
                "BackgroundModeEnabled",
                V::Dw(0),
                V::Absent,
            ),
        ],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Edge",
            "StartupBoostEnabled",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "onedrive",
        "Отключить OneDrive",
        "Политика DisableFileSyncNGSC + удаление автозапуска из реестра",
        Cat::Perf,
        Risk::Moderate,
        true,
        vec![Action::Custom(onedrive)],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\OneDrive",
            "DisableFileSyncNGSC",
            V::Dw(1),
        ),
    ));
    v.push(def("onedrive_prelogin", "OneDrive: не перед входом в систему",
        "PreventNetworkTrafficPreUserSignIn=1 — сетевой трафик OneDrive до входа пользователя запрещён",
        Cat::Perf, Risk::Safe, false,
        vec![r(Hive::Lm, r"SOFTWARE\Microsoft\OneDrive", "PreventNetworkTrafficPreUserSignIn", V::Dw(1), V::Absent)],
        cr(Hive::Lm, r"SOFTWARE\Microsoft\OneDrive", "PreventNetworkTrafficPreUserSignIn", V::Dw(1))));
    v.push(def("hibernate_reduced", "Уменьшить файл гибернации",
        "powercfg /hibernate /type reduced — hiberfil.sys меньше, гибернация и быстрый запуск работают",
        Cat::Perf, Risk::Safe, false,
        vec![Action::Custom(hibernate_reduced)], Check::Custom(|| None)));
    v.push(def("prefetch", "Отключить Prefetch",
        "EnablePrefetcher=0 — меньше записи на диск, но медленнее запуск программ",
        Cat::Perf, Risk::Moderate, true,
        vec![r(Hive::Lm, r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters", "EnablePrefetcher", V::Dw(0), V::Dw(3))],
        cr(Hive::Lm, r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters", "EnablePrefetcher", V::Dw(0))));
    v.push(def(
        "driver_auto",
        "Отключить автообновление драйверов",
        "Windows Update не будет скачивать драйверы устройств автоматически",
        Cat::Perf,
        Risk::Moderate,
        true,
        vec![
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\DeviceMetadata",
                "PreventDeviceMetadataFromNetwork",
                V::Dw(1),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching",
                "SearchOrderConfig",
                V::Dw(0),
                V::Dw(1),
            ),
        ],
        cr(
            Hive::Lm,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching",
            "SearchOrderConfig",
            V::Dw(0),
        ),
    ));

    // ===================== ИГРЫ =====================
    v.push(def(
        "game_dvr",
        "Отключить Xbox Game DVR",
        "Фоновая запись игр и клипы Win+G выключены — прирост FPS",
        Cat::Gaming,
        Risk::Safe,
        false,
        vec![
            r(
                Hive::Cu,
                r"System\GameConfigStore",
                "GameDVR_Enabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
                "AppCaptureEnabled",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\GameDVR",
                "AllowGameDVR",
                V::Dw(0),
                V::Absent,
            ),
        ],
        Check::All(vec![
            cr(
                Hive::Cu,
                r"System\GameConfigStore",
                "GameDVR_Enabled",
                V::Dw(0),
            ),
            cr(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\GameDVR",
                "AllowGameDVR",
                V::Dw(0),
            ),
        ]),
    ));
    v.push(def(
        "game_mode",
        "Отключить игровой режим",
        "Game Mode off — часть игр работает стабильнее без автоматического приоритетов Windows",
        Cat::Gaming,
        Risk::Safe,
        false,
        vec![r(
            Hive::Cu,
            r"Software\Microsoft\GameBar",
            "AutoGameModeEnabled",
            V::Dw(0),
            V::Dw(1),
        )],
        cr(
            Hive::Cu,
            r"Software\Microsoft\GameBar",
            "AutoGameModeEnabled",
            V::Dw(0),
        ),
    ));
    v.push(def("mm_profile", "Мультимедийный профиль для игр",
        "Приоритет MMCSS: NetworkThrottlingIndex, SystemResponsiveness и приоритет GPU/CPU для игр. Не гарантирует снижение пинга — влияет только на мультимедийный класс",
        Cat::Gaming, Risk::Safe, true, vec![
            r(Hive::Lm, MM, "NetworkThrottlingIndex", V::Dw(0xFFFF_FFFF), V::Absent),
            r(Hive::Lm, MM, "SystemResponsiveness", V::Dw(0), V::Dw(20)),
            r(Hive::Lm, MM_GAMES, "GPU Priority", V::Dw(8), V::Absent),
            r(Hive::Lm, MM_GAMES, "Priority", V::Dw(6), V::Absent),
            r(Hive::Lm, MM_GAMES, "Scheduling Category", V::S("High"), V::S("Medium")),
            r(Hive::Lm, MM_GAMES, "SFIO Priority", V::S("High"), V::S("Normal")),
        ], cr(Hive::Lm, MM, "NetworkThrottlingIndex", V::Dw(0xFFFF_FFFF))));
    v.push(def(
        "mouse_accel",
        "Отключить ускорение мыши",
        "«Повышенная точность указателя» off — движение 1:1, нужно для игр",
        Cat::Gaming,
        Risk::Safe,
        true,
        vec![
            r(
                Hive::Cu,
                r"Control Panel\Mouse",
                "MouseSpeed",
                V::S("0"),
                V::S("1"),
            ),
            r(
                Hive::Cu,
                r"Control Panel\Mouse",
                "MouseThreshold1",
                V::S("0"),
                V::S("6"),
            ),
            r(
                Hive::Cu,
                r"Control Panel\Mouse",
                "MouseThreshold2",
                V::S("0"),
                V::S("10"),
            ),
        ],
        cr(Hive::Cu, r"Control Panel\Mouse", "MouseSpeed", V::S("0")),
    ));
    v.push(def(
        "hags",
        "Аппаратное планирование GPU (HAGS)",
        "HwSchMode=2 — планировщик GPU (требуется поддержка драйвером)",
        Cat::Gaming,
        Risk::Moderate,
        true,
        vec![r(
            Hive::Lm,
            r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
            "HwSchMode",
            V::Dw(2),
            V::Dw(1),
        )],
        cr(
            Hive::Lm,
            r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
            "HwSchMode",
            V::Dw(2),
        ),
    ));
    for (id, name, svc, restore) in [
        (
            "xbox_auth",
            "Отключить Xbox Live Auth",
            "XblAuthManager",
            3u32,
        ),
        (
            "xbox_save",
            "Отключить Xbox Live Game Save",
            "XblGameSave",
            3,
        ),
        (
            "xbox_net",
            "Отключить Xbox Network Service",
            "XboxNetApiSvc",
            3,
        ),
    ] {
        v.push(def(
            id,
            name,
            "Фоновая служба Xbox не нужна для одиночных игр",
            Cat::Gaming,
            Risk::Moderate,
            true,
            vec![Action::Service {
                name: svc,
                on: 4,
                off: restore,
            }],
            Check::ServiceDisabled(svc),
        ));
    }

    // ===================== СЕТЬ =====================
    v.push(def(
        "nagle",
        "Отключить алгоритм Нэгла",
        "TcpAckFrequency=1 и TCPNoDelay=1 на всех сетевых адаптерах — ниже задержка",
        Cat::Network,
        Risk::Moderate,
        true,
        vec![Action::Custom(nagle)],
        Check::Custom(nagle_state),
    ));
    v.push(def(
        "ipv6_off",
        "Отключить IPv6",
        "DisabledComponents=0xFF — только IPv4 (некоторые локальные сервисы могут сломаться)",
        Cat::Network,
        Risk::Moderate,
        true,
        vec![r(
            Hive::Lm,
            r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters",
            "DisabledComponents",
            V::Dw(0xFF),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters",
            "DisabledComponents",
            V::Dw(0xFF),
        ),
    ));
    v.push(def(
        "llmnr",
        "Отключить LLMNR",
        "Политика EnableMulticast=0 — защита от LLMNR-спуфинга в сети",
        Cat::Network,
        Risk::Safe,
        true,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows NT\DNSClient",
            "EnableMulticast",
            V::Dw(0),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows NT\DNSClient",
            "EnableMulticast",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "background_apps",
        "Отключить фоновые приложения",
        "GlobalUserDisabled=1 — приложения не работают и не обновляются в фоне",
        Cat::Network,
        Risk::Moderate,
        false,
        vec![r(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
            "GlobalUserDisabled",
            V::Dw(1),
            V::Absent,
        )],
        cr(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
            "GlobalUserDisabled",
            V::Dw(1),
        ),
    ));

    // ===================== СЛУЖБЫ =====================
    for (id, name, svc, restore) in [
        ("svc_fax", "Отключить службу Fax", "Fax", 2u32),
        (
            "svc_diagcol",
            "Отключить Diagnostic Collector",
            "diagnosticshub.standardcollector.service",
            3,
        ),
        ("svc_spooler", "Отключить службу печати", "Spooler", 2),
        ("svc_maps", "Отключить MapsBroker", "MapsBroker", 2),
        (
            "svc_geo",
            "Отключить службу геопозиции",
            "GeolocationSvc",
            3,
        ),
        ("svc_retail", "Отключить RetailDemo", "RetailDemo", 3),
        (
            "svc_pca",
            "Отключить Program Compatibility Assistant",
            "PcaSvc",
            2,
        ),
        ("svc_wer", "Отключить Windows Error Reporting", "WerSvc", 2),
        ("svc_bits", "Отключить BITS", "BITS", 2),
        ("svc_wuau", "Отключить Windows Update", "wuauserv", 2),
    ] {
        let risk = if id == "svc_wuau" || id == "svc_bits" {
            Risk::Risky
        } else {
            Risk::Moderate
        };
        v.push(def(
            id,
            name,
            "Фоновая служба Windows отключена; обратимо через тумблер",
            Cat::Services,
            risk,
            true,
            vec![Action::Service {
                name: svc,
                on: 4,
                off: restore,
            }],
            Check::ServiceDisabled(svc),
        ));
    }
    v.push(def("compat_tasks", "Отключить задачи совместимости",
        "Задачи Microsoft Compatibility Appraiser и ProgramDataUpdater больше не собирают данные о программах",
        Cat::Services, Risk::Moderate, false,
        vec![Action::Custom(compat_tasks)], Check::Custom(compat_tasks_state)));

    // ===================== БЕЗОПАСНОСТЬ (риск!) =====================
    v.push(def("defender_rt", "Отключить защиту Defender в реальном времени",
        "RISK: DisableRealtimeMonitoring — вирусы не будут блокироваться. Tamper Protection может переопределить политику",
        Cat::Security, Risk::Risky, true,
        vec![r(Hive::Lm, r"SOFTWARE\Policies\Microsoft\Windows Defender\Real-Time Protection", "DisableRealtimeMonitoring", V::Dw(1), V::Absent)],
        cr(Hive::Lm, r"SOFTWARE\Policies\Microsoft\Windows Defender\Real-Time Protection", "DisableRealtimeMonitoring", V::Dw(1))));
    v.push(def(
        "smartscreen",
        "Отключить SmartScreen",
        "RISK: меньше проверок скачанных файлов и сайтов",
        Cat::Security,
        Risk::Risky,
        false,
        vec![
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\System",
                "EnableSmartScreen",
                V::Dw(0),
                V::Absent,
            ),
            r(
                Hive::Cu,
                r"Software\Microsoft\Windows\CurrentVersion\AppHost",
                "EnableWebContentEvaluation",
                V::Dw(0),
                V::Absent,
            ),
        ],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\System",
            "EnableSmartScreen",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "uac_silent",
        "UAC без запроса для администратора",
        "RISK: ConsentPromptBehaviorAdmin=0 — программы получают права без подтверждения",
        Cat::Security,
        Risk::Risky,
        true,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
            "ConsentPromptBehaviorAdmin",
            V::Dw(0),
            V::Dw(5),
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
            "ConsentPromptBehaviorAdmin",
            V::Dw(0),
        ),
    ));
    v.push(def(
        "uac_no_dim",
        "UAC без затемнения экрана",
        "PromptOnSecureDesktop=0 — запрос UAC без переключения на безопасный стол",
        Cat::Security,
        Risk::Moderate,
        true,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
            "PromptOnSecureDesktop",
            V::Dw(0),
            V::Dw(1),
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
            "PromptOnSecureDesktop",
            V::Dw(0),
        ),
    ));
    v.push(def("wu_disable", "Отключить автообновления Windows",
        "RISK: NoAutoUpdate=1 — система перестанет получать обновления безопасности. Использовать только на изолированном тестовом ПК",
        Cat::Security, Risk::Risky, false,
        vec![r(Hive::Lm, r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU", "NoAutoUpdate", V::Dw(1), V::Absent)],
        cr(Hive::Lm, r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU", "NoAutoUpdate", V::Dw(1))));
    v.push(def(
        "defender_samples",
        "Не отправлять образцы в Defender",
        "SubmitSamplesConsent=2 — файлы не отправляются в облако Microsoft для анализа",
        Cat::Security,
        Risk::Moderate,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows Defender\Spynet",
            "SubmitSamplesConsent",
            V::Dw(2),
            V::Dw(1),
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows Defender\Spynet",
            "SubmitSamplesConsent",
            V::Dw(2),
        ),
    ));
    v.push(def(
        "smartscreen_no_override",
        "Запретить обход SmartScreen",
        "PreventOverrideForFilesInShell=1 — нельзя запустить файл в обход предупреждения",
        Cat::Security,
        Risk::Moderate,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\System",
            "PreventOverrideForFilesInShell",
            V::Dw(1),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\System",
            "PreventOverrideForFilesInShell",
            V::Dw(1),
        ),
    ));
    v.push(def(
        "firewall_off",
        "Отключить брандмауэр Windows",
        "RISK: netsh advfirewall set allprofiles state off — все порты доступны",
        Cat::Security,
        Risk::Risky,
        false,
        vec![Action::Custom(firewall)],
        Check::Custom(firewall_state),
    ));

    // ===================== ДОПОЛНИТЕЛЬНО =====================
    v.push(def(
        "last_access",
        "Отключить метку последнего доступа NTFS",
        "fsutil disablelastaccess=1 — меньше записи при чтении файлов",
        Cat::Advanced,
        Risk::Safe,
        false,
        vec![Action::Custom(last_access)],
        Check::Custom(last_access_state),
    ));
    v.push(def(
        "eight_dot_three",
        "Отключить 8.3-имена файлов",
        "fsutil disable8dot3=1 — меньше операций с ФС (старый софт может сломаться)",
        Cat::Advanced,
        Risk::Risky,
        false,
        vec![Action::Custom(eight_dot_three)],
        Check::Custom(eight_dot_three_state),
    ));
    v.push(def(
        "autorun_off",
        "Отключить автозапуск накопителей",
        "NoDriveTypeAutoRun=0xFF — флешки не запускаются сами",
        Cat::Advanced,
        Risk::Safe,
        false,
        vec![r(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer",
            "NoDriveTypeAutoRun",
            V::Dw(255),
            V::Absent,
        )],
        cr(
            Hive::Cu,
            r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer",
            "NoDriveTypeAutoRun",
            V::Dw(255),
        ),
    ));
    v.push(def(
        "no_auto_reboot",
        "Не перезагружать при обновлениях",
        "NoAutoRebootWithLoggedOnUsers=1 — Windows не перезагрузится сам при работе",
        Cat::Advanced,
        Risk::Safe,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU",
            "NoAutoRebootWithLoggedOnUsers",
            V::Dw(1),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU",
            "NoAutoRebootWithLoggedOnUsers",
            V::Dw(1),
        ),
    ));
    v.push(def(
        "au_active_hours",
        "Часы активности 09:00–17:00",
        "ActiveHoursStart/End — Windows не перезагрузит ПК для обновлений в рабочее время",
        Cat::Advanced,
        Risk::Safe,
        false,
        vec![
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate",
                "ActiveHoursStart",
                V::Dw(9),
                V::Absent,
            ),
            r(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate",
                "ActiveHoursEnd",
                V::Dw(17),
                V::Absent,
            ),
        ],
        Check::All(vec![
            cr(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate",
                "ActiveHoursStart",
                V::Dw(9),
            ),
            cr(
                Hive::Lm,
                r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate",
                "ActiveHoursEnd",
                V::Dw(17),
            ),
        ]),
    ));
    v.push(def(
        "au_notify",
        "Уведомлять об обновлениях перед установкой",
        "AUOptions=3 — обновления скачиваются автоматически, но установка требует подтверждения",
        Cat::Advanced,
        Risk::Moderate,
        false,
        vec![r(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU",
            "AUOptions",
            V::Dw(3),
            V::Absent,
        )],
        cr(
            Hive::Lm,
            r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU",
            "AUOptions",
            V::Dw(3),
        ),
    ));
    v.push(def(
        "system_sounds",
        "Отключить системные звуки",
        "Схема «Без звука» для событий Windows",
        Cat::Advanced,
        Risk::Safe,
        false,
        vec![r(
            Hive::Cu,
            r"AppEvents\Schemes",
            "",
            V::S(".None"),
            V::S(".Default"),
        )],
        cr(Hive::Cu, r"AppEvents\Schemes", "", V::S(".None")),
    ));

    v
}

const MM_GAMES: &str = concat!(
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
    r"\Games"
);

// ---------------------------------------------------------------------------
// Публичный API
// ---------------------------------------------------------------------------

#[derive(Serialize, Clone)]
pub struct TweakInfo {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub category: String,
    pub risk: String,
    pub reboot: bool,
    pub admin: bool,
    pub state: String,
}

fn needs_admin(t: &TweakDef) -> bool {
    t.actions.iter().any(|a| {
        matches!(
            a,
            Action::Reg { hive: Hive::Lm, .. }
                | Action::Service { .. }
                | Action::Custom(_)
        )
    })
}

pub fn list_tweaks() -> Vec<TweakInfo> {
    catalog()
        .iter()
        .map(|t| TweakInfo {
            id: t.id.to_string(),
            name: t.name.to_string(),
            desc: t.desc.to_string(),
            category: t.cat.id().to_string(),
            risk: match t.risk {
                Risk::Safe => "safe",
                Risk::Moderate => "moderate",
                Risk::Risky => "risky",
            }
            .to_string(),
            reboot: t.reboot,
            admin: needs_admin(t),
            state: match check_ok(&t.check) {
                Some(true) => "on",
                Some(false) => "off",
                None => "unknown",
            }
            .to_string(),
        })
        .collect()
}

fn apply_def(t: &TweakDef, enable: bool) -> Result<(), String> {
    let mut errs = Vec::new();
    for a in &t.actions {
        let res = match a {
            Action::Reg {
                hive,
                path,
                name,
                on,
                off,
            } => write_v(*hive, path, name, if enable { *on } else { *off }),
            Action::Service { name, on, off } => {
                service_ctl(name, if enable { *on } else { *off });
                if service_start(name) == Some(if enable { *on } else { *off }) {
                    Ok(())
                } else {
                    Err(format!("служба {name}: не удалось установить Start"))
                }
            }
            Action::Custom(f) => f(enable),
        };
        if let Err(e) = res {
            errs.push(e);
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs.join("; "))
    }
}

pub fn apply_tweak(id: &str, enable: bool) -> Result<(), String> {
    let t = catalog()
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("неизвестный тик: {id}"))?;
    apply_def(&t, enable)
}

#[derive(Serialize, Clone)]
pub struct TweakResult {
    pub id: String,
    pub ok: bool,
    pub message: String,
}

pub fn apply_all(enable: bool, include_risky: bool) -> Vec<TweakResult> {
    catalog()
        .iter()
        .map(|t| {
            if enable && !include_risky && t.risk == Risk::Risky {
                return TweakResult {
                    id: t.id.to_string(),
                    ok: true,
                    message: "пропущен (риск)".to_string(),
                };
            }
            match apply_def(t, enable) {
                Ok(()) => TweakResult {
                    id: t.id.to_string(),
                    ok: true,
                    message: String::new(),
                },
                Err(e) => TweakResult {
                    id: t.id.to_string(),
                    ok: false,
                    message: e,
                },
            }
        })
        .collect()
}

pub fn is_admin() -> bool {
    RegKey::predef(HLM)
        .open_subkey_with_flags("SOFTWARE", KEY_SET_VALUE)
        .is_ok()
}

pub fn restart_explorer() -> Result<(), String> {
    let _ = run("taskkill", &["/f", "/im", "explorer.exe"]);
    Command::new("cmd")
        .args(["/C", "start", "explorer.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("explorer: {e}"))?;
    Ok(())
}

pub fn create_restore_point() -> Result<String, String> {
    run(
        "powershell",
        &[
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "Checkpoint-Computer -Description 'RustTweaker' -RestorePointType 'MODIFY_SETTINGS'",
        ],
    )
    .map(|_| "Точка восстановления создана".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_has_unique_ids_and_all_categories() {
        let items = catalog();
        assert!(
            items.len() >= 90,
            "каталог слишком маленький: {}",
            items.len()
        );
        let ids: HashSet<&str> = items.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), items.len(), "найдены дубликаты id");
        for cat in [
            "privacy", "ui", "perf", "gaming", "network", "services", "security", "advanced",
        ] {
            assert!(
                items.iter().any(|t| t.cat.id() == cat),
                "пустая категория {cat}"
            );
        }
        // Каждый рискованный твик обязан быть промаркирован.
        let risky = items.iter().filter(|t| t.risk == Risk::Risky).count();
        assert!(risky >= 5, "рискованные твики не помечены");
    }

    #[test]
    fn public_info_is_serializable() {
        let list = list_tweaks();
        assert_eq!(list.len(), catalog().len());
        for t in &list {
            assert!(matches!(t.state.as_str(), "on" | "off" | "unknown"));
            assert!(matches!(t.risk.as_str(), "safe" | "moderate" | "risky"));
        }
        assert!(serde_json::to_string(&list).is_ok());
    }
}
