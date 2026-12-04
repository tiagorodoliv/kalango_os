//! Configurações → Idioma e região → DATA E HORA, como no Ubuntu.
//!
//! Tudo pelo `timedatectl` (systemd-timedated): fuso, hora automática pela
//! internet (NTP, `systemd-timesyncd`) e hora manual. O polkit libera fuso e NTP
//! sem senha para administradores na sessão local
//! (`/usr/share/polkit-1/rules.d/50-kalango-data-hora.rules`); acertar a hora à mão
//! pede a senha (janela do lxpolkit).
//!
//! **Fuso automático:** com a opção ligada (`fuso-automatico=on` em
//! `~/.config/kalango/data-hora.conf`), a área de trabalho pergunta o fuso pelo
//! endereço de internet ao serviço de GeoIP do KDE (o mesmo que instaladores
//! Calamares usam) ao entrar e a cada hora, e troca se mudou (viagem).
//!
//! Dual boot com Windows: o Windows guarda a hora local no relógio da placa e o
//! Linux lê como UTC (a hora fica errada pela diferença do fuso). Com o NTP
//! ligado, o Linux acerta sozinho ao entrar.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::common::i18n::tr;
use crate::{AppWindow, Device, Mode};

/// Serviço de GeoIP (JSON com `time_zone`).
const GEOIP_URL: &str = "https://geoip.kde.org/v1/calamares";
/// Quantos fusos a busca mostra.
const MAX_RESULTS: usize = 60;

/// Estado do `timedatectl show`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct State {
    pub timezone: String,
    /// Hora automática pela internet ligada.
    pub ntp: bool,
    /// Há um serviço de NTP instalado (sem ele não dá para ligar).
    pub can_ntp: bool,
    /// O relógio já foi acertado pela internet.
    pub synced: bool,
}

/// Lê a saída de `timedatectl show` (linhas `Chave=valor`).
pub fn parse_show(text: &str) -> State {
    let mut s = State::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let yes = v.trim() == "yes";
        match k.trim() {
            "Timezone" => s.timezone = v.trim().to_string(),
            "NTP" => s.ntp = yes,
            "CanNTP" => s.can_ntp = yes,
            "NTPSynchronized" => s.synced = yes,
            _ => {}
        }
    }
    s
}

/// Estado atual do sistema.
pub fn state() -> State {
    Command::new("timedatectl")
        .arg("show")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| parse_show(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

/// Todos os fusos (`timedatectl list-timezones`), lidos uma vez.
fn zones() -> &'static [String] {
    static ZONES: OnceLock<Vec<String>> = OnceLock::new();
    ZONES.get_or_init(|| {
        Command::new("timedatectl")
            .arg("list-timezones")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect())
            .unwrap_or_default()
    })
}

/// Fuso válido para o `timedatectl` (nome do tz database, sem `..`).
pub fn valid_zone(zone: &str) -> bool {
    !zone.is_empty()
        && !zone.contains("..")
        && !zone.starts_with('/')
        && zone.chars().all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c))
}

/// Texto do fuso para mostrar: "America/Sao_Paulo" → "America / Sao Paulo".
pub fn pretty(zone: &str) -> String {
    zone.replace('_', " ").replace('/', " / ")
}

/// Fusos que combinam com a busca (sem diferenciar maiúsculas, acentos de
/// digitação ignorados: "são paulo" acha Sao_Paulo).
pub fn filter<'a>(all: &'a [String], query: &str) -> Vec<&'a String> {
    let fold = |s: &str| -> String {
        s.chars()
            .map(|c| match c {
                'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
                'é' | 'ê' | 'è' => 'e',
                'í' => 'i',
                'ó' | 'ô' | 'õ' | 'ö' => 'o',
                'ú' | 'ü' => 'u',
                'ç' => 'c',
                '_' | '/' => ' ',
                c => c,
            })
            .collect::<String>()
            .to_lowercase()
    };
    let words: Vec<String> = fold(query).split_whitespace().map(str::to_string).collect();
    all.iter().filter(|z| {
        let name = fold(z);
        words.iter().all(|w| name.contains(w.as_str()))
    })
    .take(MAX_RESULTS)
    .collect()
}

/// Roda o `timedatectl` com os argumentos; erro em texto.
fn timedatectl(args: &[&str]) -> Result<(), String> {
    let out = Command::new("timedatectl")
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("timedatectl: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Troca o fuso do sistema.
pub fn set_timezone(zone: &str) -> Result<(), String> {
    if !valid_zone(zone) {
        return Err(format!("fuso inválido: {zone}"));
    }
    timedatectl(&["set-timezone", zone])
}

/// Hora digitada à mão ("2026-12-04 14:30" ou com segundos) no formato do
/// `timedatectl set-time`; `None` se não for uma data/hora válida.
pub fn parse_manual(text: &str) -> Option<String> {
    let t = text.trim();
    let (date, time) = t.split_once(' ')?;
    let d: Vec<u32> = date.split('-').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let h: Vec<u32> = time.trim().split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [y, mo, da] = d[..] else { return None };
    let (hh, mi, ss) = match h[..] {
        [a, b] => (a, b, 0),
        [a, b, c] => (a, b, c),
        _ => return None,
    };
    chrono::NaiveDate::from_ymd_opt(y as i32, mo, da)?.and_hms_opt(hh, mi, ss)?;
    if !(2000..=2100).contains(&y) {
        return None;
    }
    Some(format!("{y:04}-{mo:02}-{da:02} {hh:02}:{mi:02}:{ss:02}"))
}

/// `data-hora.conf`.
fn conf_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("kalango/data-hora.conf"))
}

/// Fuso automático ligado (`fuso-automatico=on`).
pub fn auto_timezone() -> bool {
    conf_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .is_some_and(|t| t.lines().any(|l| l.trim() == "fuso-automatico=on"))
}

fn save_auto_timezone(on: bool) -> std::io::Result<()> {
    let Some(path) = conf_path() else { return Ok(()) };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, format!("fuso-automatico={}\n", if on { "on" } else { "off" }))
}

/// Tira o `time_zone` da resposta do GeoIP (JSON pequeno).
pub fn parse_geoip(json: &str) -> Option<String> {
    let at = json.find("\"time_zone\"")?;
    let rest = &json[at + "\"time_zone\"".len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let zone = &rest[..rest.find('"')?];
    valid_zone(zone).then(|| zone.to_string())
}

/// Fuso do lugar onde a máquina está, pelo endereço de internet (wget ou curl).
pub fn detect_timezone() -> Option<String> {
    let attempts: [(&str, &[&str]); 2] =
        [("wget", &["-q", "-T", "8", "-t", "1", "-O", "-", GEOIP_URL]), ("curl", &["-s", "-m", "8", GEOIP_URL])];
    for (program, args) in attempts {
        let Ok(out) = Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output() else {
            continue;
        };
        if out.status.success() {
            return parse_geoip(&String::from_utf8_lossy(&out.stdout));
        }
    }
    None
}

/// Fuso automático: descobre e troca se for outro. Devolve o fuso novo.
pub fn apply_auto_timezone() -> Result<Option<String>, String> {
    let zone = detect_timezone().ok_or_else(|| {
        tr("Could not find your location (no internet?).", "Não foi possível achar sua localização (sem internet?).")
            .to_string()
    })?;
    if zones().iter().any(|z| *z == zone) && state().timezone != zone {
        set_timezone(&zone)?;
        return Ok(Some(zone));
    }
    Ok(None)
}

/// Deslocamento do fuso atual em relação ao UTC ("UTC−03:00").
fn current_offset() -> String {
    let secs = chrono::Local::now().offset().local_minus_utc();
    let sign = if secs < 0 { '−' } else { '+' };
    let m = secs.abs() / 60;
    format!("UTC{sign}{:02}:{:02}", m / 60, m % 60)
}

/// Põe o estado na página.
fn refresh(ui: &AppWindow) {
    let s = state();
    let d = ui.global::<Device>();
    d.set_tz_name(if s.timezone.is_empty() { "".into() } else { format!("{} · {}", pretty(&s.timezone), current_offset()).into() });
    d.set_tz_auto(auto_timezone());
    d.set_time_ntp(s.ntp);
    d.set_time_can_ntp(s.can_ntp);
    d.set_time_synced(s.synced);
    d.set_time_now(chrono::Local::now().format("%Y-%m-%d %H:%M").to_string().into());
}

/// Roda `work` numa thread e mostra o resultado na página.
fn run(ui: &AppWindow, work: impl FnOnce() -> Result<String, String> + Send + 'static) {
    let d = ui.global::<Device>();
    d.set_time_busy(true);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result = work();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            let d = ui.global::<Device>();
            d.set_time_busy(false);
            match result {
                Ok(msg) => {
                    d.set_time_error(false);
                    d.set_time_message(msg.into());
                }
                Err(msg) => {
                    d.set_time_error(true);
                    d.set_time_message(msg.into());
                }
            }
            refresh(&ui);
        });
    });
}

/// Área de trabalho: fuso automático ao entrar (depois da rede subir) e a
/// cada hora. Devolve o timer (fica vivo com a janela).
pub fn install_auto(mode: Mode) -> Option<Timer> {
    if mode != Mode::Desktop || !crate::shell::session::is_native() {
        return None;
    }
    let check = || {
        if auto_timezone() {
            std::thread::spawn(|| {
                if let Err(err) = apply_auto_timezone() {
                    eprintln!("kalango-shell: fuso automático: {err}");
                }
            });
        }
    };
    Timer::single_shot(Duration::from_secs(20), check);
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(3600), check);
    Some(timer)
}

/// Liga a seção DATA E HORA (Configurações). Devolve o timer que atualiza a
/// hora mostrada.
pub fn install(ui: &AppWindow, mode: Mode) -> Option<Timer> {
    if mode != Mode::Settings {
        return None;
    }
    refresh(ui);
    let native = crate::shell::session::is_native();
    let d = ui.global::<Device>();

    d.on_filter_timezones(|query| {
        let list: Vec<SharedString> = filter(zones(), &query).into_iter().map(|z| z.as_str().into()).collect();
        ModelRc::from(Rc::new(VecModel::from(list)))
    });
    d.on_pretty_timezone(|zone| pretty(&zone).into());

    let weak = ui.as_weak();
    d.on_set_timezone(move |zone| {
        let Some(ui) = weak.upgrade() else { return };
        let zone = zone.to_string();
        if !native {
            return;
        }
        // Escolher à mão desliga o automático (senão ele trocaria de volta).
        let _ = save_auto_timezone(false);
        run(&ui, move || set_timezone(&zone).map(|()| tr("Time zone changed.", "Fuso horário trocado.").to_string()));
    });

    let weak = ui.as_weak();
    d.on_set_auto_timezone(move |on| {
        let Some(ui) = weak.upgrade() else { return };
        if let Err(err) = save_auto_timezone(on) {
            eprintln!("kalango-shell: data-hora.conf: {err}");
        }
        if !on || !native {
            refresh(&ui);
            return;
        }
        run(&ui, || {
            apply_auto_timezone().map(|z| match z {
                Some(z) => format!("{} {}", tr("Time zone changed to", "Fuso trocado para"), pretty(&z)),
                None => tr("The time zone is already right.", "O fuso já está certo.").to_string(),
            })
        });
    });

    let weak = ui.as_weak();
    d.on_set_ntp(move |on| {
        let Some(ui) = weak.upgrade() else { return };
        if !native {
            return;
        }
        run(&ui, move || {
            timedatectl(&["set-ntp", if on { "true" } else { "false" }]).map(|()| String::new())
        });
    });

    let weak = ui.as_weak();
    d.on_set_manual_time(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        let Some(when) = parse_manual(&text) else {
            let d = ui.global::<Device>();
            d.set_time_error(true);
            d.set_time_message(tr("Use the format 2026-12-04 14:30.", "Use o formato 2026-12-04 14:30.").into());
            return;
        };
        if !native {
            return;
        }
        run(&ui, move || timedatectl(&["set-time", &when]).map(|()| tr("Time set.", "Hora acertada.").to_string()));
    });

    // Hora mostrada (e estado do NTP) a cada 30 s com as Configurações abertas.
    let weak = ui.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(30), move || {
        if let Some(ui) = weak.upgrade() {
            refresh(&ui);
        }
    });
    Some(timer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estado_do_timedatectl() {
        let s = parse_show("Timezone=America/Sao_Paulo\nLocalRTC=no\nCanNTP=yes\nNTP=yes\nNTPSynchronized=no\n");
        assert_eq!(s, State { timezone: "America/Sao_Paulo".into(), ntp: true, can_ntp: true, synced: false });
        assert_eq!(parse_show("CanNTP=no\nNTP=no\n").can_ntp, false);
    }

    #[test]
    fn busca_de_fusos() {
        let all: Vec<String> =
            ["America/Sao_Paulo", "America/New_York", "Europe/Lisbon", "UTC"].map(String::from).to_vec();
        assert_eq!(filter(&all, "são paulo"), [&all[0]]);
        assert_eq!(filter(&all, "america"), [&all[0], &all[1]]);
        assert_eq!(filter(&all, "").len(), 4);
        assert!(filter(&all, "xyz").is_empty());
        assert_eq!(pretty("America/Sao_Paulo"), "America / Sao Paulo");
    }

    #[test]
    fn fuso_valido_e_geoip() {
        assert!(valid_zone("America/Argentina/Buenos_Aires") && valid_zone("Etc/GMT+3"));
        assert!(!valid_zone("../etc/shadow") && !valid_zone("/etc") && !valid_zone("a b") && !valid_zone(""));
        let json = r#"{"country_code":"BR","time_zone":"America/Sao_Paulo"}"#;
        assert_eq!(parse_geoip(json).as_deref(), Some("America/Sao_Paulo"));
        assert_eq!(parse_geoip(r#"{"time_zone": "x;rm"}"#), None);
        assert_eq!(parse_geoip("{}"), None);
    }

    #[test]
    fn hora_manual() {
        assert_eq!(parse_manual("2026-12-04 14:30").as_deref(), Some("2026-12-04 14:30:00"));
        assert_eq!(parse_manual(" 2026-1-4 9:05:07 ").as_deref(), Some("2026-01-04 09:05:07"));
        assert_eq!(parse_manual("2026-02-30 10:00"), None);
        assert_eq!(parse_manual("2026-12-04 25:00"), None);
        assert_eq!(parse_manual("ontem"), None);
    }
}
