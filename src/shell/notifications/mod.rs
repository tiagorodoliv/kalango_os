//! Notificações da área de trabalho, como no Ubuntu: balões no canto da tela,
//! uma lista embaixo do relógio (ao lado do calendário), "Não perturbe" e a
//! escolha, app por app, em Configurações → Notificações.
//!
//! Três partes, em processos diferentes:
//! - `server` (Linux): o processo `kalango-shell --notificacoes`, que atende o
//!   `org.freedesktop.Notifications` no D-Bus da sessão (o `notify-send`, o
//!   Firefox, o Thunar...), guarda o histórico e desenha os balões
//!   (módulo `popup`, camada layer-shell como o aviso de volume);
//! - este módulo: o modelo (histórico, escolhas, limpeza do texto), lido pelo
//!   calendário, pela barra e pelas Configurações;
//! - os pedidos de quem mostra a lista (dispensar, limpar, clicar), que vão ao
//!   servidor pela interface `org.kalango.Notificacoes` (no mesmo nome do
//!   D-Bus, então a ativação abre o servidor se ele não estiver rodando).
//!
//! Arquivos:
//! - `$XDG_RUNTIME_DIR/kalango-notificacoes/historico`: a lista (some ao sair
//!   da sessão, como no GNOME), gravada pelo servidor a cada mudança; as
//!   imagens enviadas pelos apps ficam na mesma pasta (`<id>.png`);
//! - `~/.config/kalango/notificacoes.conf`: "Não perturbe" e as escolhas por app;
//! - `~/.local/state/kalango/notificacoes-apps`: apps que já mandaram
//!   notificação (a lista da página das Configurações).

#[cfg(target_os = "linux")]
mod popup;
#[cfg(target_os = "linux")]
pub mod server;

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::common::i18n::{lang, tr, Lang};
use crate::{AppWindow, Mode, NotificationAction, NotificationApp, NotificationItem, Notifications, Shell};

/// Nome do serviço no D-Bus (o da especificação de notificações).
pub const BUS_NAME: &str = "org.freedesktop.Notifications";
/// Caminho do objeto no D-Bus.
pub const OBJECT_PATH: &str = "/org/freedesktop/Notifications";
/// Interface própria do KalangOS para a lista (dispensar, limpar, acionar).
pub const CONTROL_IFACE: &str = "org.kalango.Notificacoes";
/// Argumento do processo do servidor.
pub const SERVER_ARG: &str = "--notificacoes";
/// Quantas notificações a lista guarda (as mais antigas saem).
pub const MAX_HISTORY: usize = 50;

/// Uma notificação recebida.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    /// Número dado pelo servidor (o que o app recebe de volta).
    pub id: u32,
    /// Quando chegou (segundos desde 1970).
    pub time: i64,
    /// Chave do app para as escolhas: o `desktop-entry` que ele mandou ou o nome.
    pub app_key: String,
    /// Nome do app para mostrar.
    pub app_name: String,
    /// Arquivo do ícone ou da imagem ("" = sem; a lista mostra um sino).
    pub icon: String,
    pub summary: String,
    pub body: String,
    /// Ações oferecidas pelo app: (chave, rótulo). A chave "default" é o
    /// clique no corpo da notificação e não vira botão.
    pub actions: Vec<(String, String)>,
    /// Urgência crítica (bateria acabando...): aparece mesmo no "Não perturbe".
    pub critical: bool,
    /// `.desktop` do app (para abri-lo quando a notificação não tem ação).
    pub entry: String,
}

impl Notice {
    /// Tem a ação "default" (clique no corpo).
    pub fn has_default(&self) -> bool {
        self.actions.iter().any(|(k, _)| k == "default")
    }
}

// ---------------------------------------------------------------- caminhos

/// Pasta da sessão com o histórico e as imagens.
pub fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("kalango-notificacoes"))
}

/// Arquivo do histórico.
pub fn history_path() -> Option<PathBuf> {
    runtime_dir().map(|d| d.join("historico"))
}

fn config_base() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

/// `~/.config/kalango/notificacoes.conf`.
pub fn config_path() -> Option<PathBuf> {
    config_base().map(|b| b.join("kalango/notificacoes.conf"))
}

/// `~/.local/state/kalango/notificacoes-apps`.
pub fn seen_apps_path() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|b| b.join("kalango/notificacoes-apps"))
}

/// Grava `text` em `path` por um arquivo novo + `rename`: quem lê (barra,
/// calendário) nunca vê o arquivo pela metade.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

/// Data de modificação (para só reler o que mudou).
pub fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

// ---------------------------------------------------------------- texto

/// Escapa um campo de linha: `\`, tabulação e quebras de linha.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// Desfaz o [`escape`].
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Separador entre chave e rótulo das ações dentro do campo (caractere de
/// controle que nunca sobra no texto: [`clean_line`] tira todos).
const ACTION_SEP: char = '\u{1f}';

/// Tira caracteres de controle (menos tabulação e quebra de linha).
fn clean_line(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').collect()
}

/// Texto do corpo sem a marcação que alguns apps mandam (`<b>`, `<a href>`,
/// `&amp;`...). O servidor não anuncia `body-markup`, mas o Firefox, o Chrome
/// e scripts com `notify-send` mandam assim mesmo; mostrar as etiquetas cruas
/// ficaria pior que perder o negrito.
pub fn plain_text(markup: &str) -> String {
    let mut out = String::with_capacity(markup.len());
    let mut rest = markup;
    while let Some(i) = rest.find(['<', '&']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if rest.starts_with('<') {
            // Etiqueta: só se parecer uma (`<b>`, `</i>`, `<a href=...>`);
            // um "<" solto, como em "a < b", fica.
            let looks_like_tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
            match rest.find('>') {
                Some(end) if looks_like_tag => {
                    let tag = rest[1..end].trim_start_matches('/').to_ascii_lowercase();
                    if tag.starts_with("br") {
                        out.push('\n');
                    }
                    rest = &rest[end + 1..];
                }
                _ => {
                    out.push('<');
                    rest = &rest[1..];
                }
            }
        } else {
            // Entidade: &amp; &lt; &gt; &quot; &apos; &#NN; &#xNN;
            let end = rest[1..].find(';').map(|e| e + 1).filter(|e| *e <= 10);
            let decoded = end.and_then(|e| {
                let name = &rest[1..e];
                match name {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ => name
                        .strip_prefix("#x")
                        .or_else(|| name.strip_prefix("#X"))
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                        .and_then(char::from_u32),
                }
                .map(|c| (c, e))
            });
            match decoded {
                Some((c, e)) => {
                    out.push(c);
                    rest = &rest[e + 1..];
                }
                None => {
                    out.push('&');
                    rest = &rest[1..];
                }
            }
        }
    }
    out.push_str(rest);
    // Linhas em branco em sequência viram uma só.
    let mut lines: Vec<&str> = Vec::new();
    for line in out.lines().map(str::trim_end) {
        if line.is_empty() && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    clean_line(&lines.join("\n"))
}

/// Corta o texto em `max` caracteres (com reticências).
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

// ---------------------------------------------------------------- histórico

/// Cabeçalho do arquivo do histórico (versão do formato).
const HISTORY_HEADER: &str = "# kalango-notificacoes 1";

/// Uma notificação em uma linha: campos separados por tabulação.
fn notice_line(n: &Notice) -> String {
    let actions: Vec<String> = n
        .actions
        .iter()
        .map(|(k, l)| format!("{}{ACTION_SEP}{}", clean_line(k).replace('\n', " "), clean_line(l).replace('\n', " ")))
        .collect();
    [
        n.id.to_string(),
        n.time.to_string(),
        escape(&n.app_key),
        escape(&n.app_name),
        escape(&n.icon),
        escape(&n.summary),
        escape(&n.body),
        escape(&actions.join(&ACTION_SEP.to_string())),
        if n.critical { "1" } else { "0" }.to_string(),
        escape(&n.entry),
    ]
    .join("\t")
}

/// Lê uma linha de [`notice_line`]. Linhas estragadas viram `None`.
fn parse_notice_line(line: &str) -> Option<Notice> {
    let f: Vec<&str> = line.split('\t').collect();
    if f.len() < 10 {
        return None;
    }
    let parts: Vec<String> = unescape(f[7]).split(ACTION_SEP).map(str::to_string).collect();
    let actions = if parts.len() < 2 {
        Vec::new()
    } else {
        parts.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].clone(), c[1].clone())).collect()
    };
    Some(Notice {
        id: f[0].parse().ok()?,
        time: f[1].parse().ok()?,
        app_key: unescape(f[2]),
        app_name: unescape(f[3]),
        icon: unescape(f[4]),
        summary: unescape(f[5]),
        body: unescape(f[6]),
        actions,
        critical: f[8] == "1",
        entry: unescape(f[9]),
    })
}

/// Texto do arquivo do histórico (mais nova primeiro).
pub fn format_history(list: &[Notice]) -> String {
    let mut out = String::from(HISTORY_HEADER);
    out.push('\n');
    for n in list {
        out.push_str(&notice_line(n));
        out.push('\n');
    }
    out
}

/// Lê o texto do histórico.
pub fn parse_history(text: &str) -> Vec<Notice> {
    text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).filter_map(parse_notice_line).collect()
}

/// Lê o histórico da sessão (vazio se não há).
pub fn load_history() -> Vec<Notice> {
    history_path().and_then(|p| fs::read_to_string(p).ok()).map(|t| parse_history(&t)).unwrap_or_default()
}

// ---------------------------------------------------------------- escolhas

/// Como as notificações de um app aparecem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMode {
    /// Balão na tela e na lista (padrão).
    Banners,
    /// Só na lista do relógio, sem balão.
    ListOnly,
    /// Descartadas.
    Off,
}

impl AppMode {
    fn word(self) -> &'static str {
        match self {
            AppMode::Banners => "baloes",
            AppMode::ListOnly => "lista",
            AppMode::Off => "desligado",
        }
    }

    fn from_word(w: &str) -> Option<AppMode> {
        match w {
            "baloes" => Some(AppMode::Banners),
            "lista" => Some(AppMode::ListOnly),
            "desligado" => Some(AppMode::Off),
            _ => None,
        }
    }

    /// Índice no seletor da página (0 balões, 1 só a lista, 2 desligado).
    pub fn index(self) -> i32 {
        match self {
            AppMode::Banners => 0,
            AppMode::ListOnly => 1,
            AppMode::Off => 2,
        }
    }

    /// Contrário de [`AppMode::index`].
    pub fn from_index(i: i32) -> AppMode {
        match i {
            1 => AppMode::ListOnly,
            2 => AppMode::Off,
            _ => AppMode::Banners,
        }
    }
}

/// `notificacoes.conf`: "Não perturbe" e o modo de cada app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub do_not_disturb: bool,
    /// (chave do app, modo); apps fora da lista usam balões.
    pub apps: Vec<(String, AppMode)>,
}

impl Config {
    /// Lê o texto do arquivo. Formato: `nao-perturbe=on|off` e
    /// `app=<chave><TAB><baloes|lista|desligado>`.
    pub fn parse(text: &str) -> Config {
        let mut conf = Config::default();
        for line in text.lines().map(str::trim) {
            if let Some(v) = line.strip_prefix("nao-perturbe=") {
                conf.do_not_disturb = v.trim() == "on";
            } else if let Some(v) = line.strip_prefix("app=") {
                if let Some((key, mode)) = v.rsplit_once('\t') {
                    if let Some(mode) = AppMode::from_word(mode.trim()) {
                        conf.set_mode(&unescape(key), mode);
                    }
                }
            }
        }
        conf
    }

    /// Texto do arquivo.
    pub fn format(&self) -> String {
        let mut out = String::from("# Notificações do KalangOS (Configurações → Notificações).\n");
        out.push_str(&format!("nao-perturbe={}\n", if self.do_not_disturb { "on" } else { "off" }));
        for (key, mode) in &self.apps {
            out.push_str(&format!("app={}\t{}\n", escape(key), mode.word()));
        }
        out
    }

    /// Modo do app (balões se ninguém escolheu).
    pub fn mode(&self, key: &str) -> AppMode {
        self.apps.iter().find(|(k, _)| k == key).map_or(AppMode::Banners, |(_, m)| *m)
    }

    /// Muda o modo de um app (balões = o padrão, nem fica no arquivo).
    pub fn set_mode(&mut self, key: &str, mode: AppMode) {
        self.apps.retain(|(k, _)| k != key);
        if mode != AppMode::Banners {
            self.apps.push((key.to_string(), mode));
        }
    }

    /// Lê o arquivo da pessoa (padrão se não existe).
    pub fn load() -> Config {
        config_path().and_then(|p| fs::read_to_string(p).ok()).map(|t| Config::parse(&t)).unwrap_or_default()
    }

    /// Grava o arquivo da pessoa.
    pub fn save(&self) -> std::io::Result<()> {
        let path = config_path().ok_or_else(|| std::io::Error::other("sem HOME"))?;
        write_atomic(&path, &self.format())
    }
}

/// Um app que já mandou notificação (lista das Configurações).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeenApp {
    pub key: String,
    pub name: String,
    /// Arquivo do ícone do app ("" = sem).
    pub icon: String,
}

/// Lê a lista de apps vistos (`chave<TAB>nome<TAB>ícone` por linha).
pub fn parse_seen(text: &str) -> Vec<SeenApp> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let key = unescape(f.next()?);
            (!key.is_empty()).then(|| SeenApp {
                key,
                name: f.next().map(unescape).unwrap_or_default(),
                icon: f.next().map(unescape).unwrap_or_default(),
            })
        })
        .collect()
}

/// Texto da lista de apps vistos.
pub fn format_seen(apps: &[SeenApp]) -> String {
    apps.iter().map(|a| format!("{}\t{}\t{}\n", escape(&a.key), escape(&a.name), escape(&a.icon))).collect()
}

/// Lê os apps vistos.
pub fn load_seen() -> Vec<SeenApp> {
    seen_apps_path().and_then(|p| fs::read_to_string(p).ok()).map(|t| parse_seen(&t)).unwrap_or_default()
}

// ---------------------------------------------------------------- hora

const MONTHS_SHORT: [(&str, &str); 12] = [
    ("Jan", "jan"),
    ("Feb", "fev"),
    ("Mar", "mar"),
    ("Apr", "abr"),
    ("May", "mai"),
    ("Jun", "jun"),
    ("Jul", "jul"),
    ("Aug", "ago"),
    ("Sep", "set"),
    ("Oct", "out"),
    ("Nov", "nov"),
    ("Dec", "dez"),
];

/// Segundos desde 1970 agora.
pub fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Quando chegou, curto: "agora", "há 5 min", "14:32", "ontem", "4 dez".
pub fn when(time: i64, now: i64) -> String {
    use chrono::{Local, TimeZone};
    let pt = lang() == Lang::Portuguese;
    let ago = now - time;
    if ago < 60 {
        return tr("now", "agora").to_string();
    }
    if ago < 3600 {
        let m = ago / 60;
        return if pt { format!("há {m} min") } else { format!("{m} min ago") };
    }
    let (Some(t), Some(n)) = (Local.timestamp_opt(time, 0).single(), Local.timestamp_opt(now, 0).single()) else {
        return String::new();
    };
    let (td, nd) = (t.date_naive(), n.date_naive());
    if td == nd {
        return t.format("%H:%M").to_string();
    }
    if nd.pred_opt() == Some(td) {
        return tr("Yesterday", "ontem").to_string();
    }
    use chrono::Datelike;
    let (en, ptm) = MONTHS_SHORT[td.month0() as usize];
    if pt { format!("{} {ptm}", td.day()) } else { format!("{en} {}", td.day()) }
}

// ---------------------------------------------------------------- UI

/// Imagem de um arquivo de ícone (vazia se não carrega).
fn load_icon(path: &str) -> Option<Image> {
    if path.is_empty() {
        return None;
    }
    Image::load_from_path(Path::new(path)).ok()
}

/// Item da lista do Slint para uma notificação.
pub fn item_for(n: &Notice, now: i64) -> NotificationItem {
    let icon = load_icon(&n.icon);
    let actions: Vec<NotificationAction> = n
        .actions
        .iter()
        .filter(|(k, l)| k != "default" && !l.is_empty())
        .take(3)
        .map(|(k, l)| NotificationAction { key: k.into(), label: truncate(l, 24).into() })
        .collect();
    NotificationItem {
        id: n.id as i32,
        app: if n.app_name.is_empty() { tr("Notification", "Notificação").into() } else { n.app_name.as_str().into() },
        title: n.summary.as_str().into(),
        body: n.body.as_str().into(),
        time: when(n.time, now).into(),
        has_icon: icon.is_some(),
        icon: icon.unwrap_or_default(),
        critical: n.critical,
        actions: ModelRc::from(Rc::new(VecModel::from(actions))),
    }
}

/// Lista do Slint a partir do histórico.
pub fn items_model(list: &[Notice]) -> ModelRc<NotificationItem> {
    let now = now_secs();
    ModelRc::from(Rc::new(VecModel::from(list.iter().map(|n| item_for(n, now)).collect::<Vec<_>>())))
}

/// Pedidos ao servidor (interface `org.kalango.Notificacoes`), numa thread
/// para não travar a tela se o D-Bus demorar.
#[cfg(target_os = "linux")]
pub mod client {
    use super::{BUS_NAME, CONTROL_IFACE, OBJECT_PATH};

    fn connection() -> Option<zbus::blocking::Connection> {
        zbus::blocking::Connection::session()
            .map_err(|e| eprintln!("kalango-shell: notificações: sem D-Bus da sessão: {e}"))
            .ok()
    }

    /// Dispensa uma notificação (sai da lista; o app recebe "fechada pela pessoa").
    pub fn dismiss(id: u32) {
        std::thread::spawn(move || {
            if let Some(c) = connection() {
                let _ = c.call_method(Some(BUS_NAME), OBJECT_PATH, Some(CONTROL_IFACE), "Fechar", &(id,));
            }
        });
    }

    /// Limpa a lista inteira.
    pub fn clear() {
        std::thread::spawn(move || {
            if let Some(c) = connection() {
                let _ = c.call_method(Some(BUS_NAME), OBJECT_PATH, Some(CONTROL_IFACE), "Limpar", &());
            }
        });
    }

    /// Aciona uma notificação: `action` = chave do botão, ou "default" (clique no corpo).
    pub fn invoke(id: u32, action: String) {
        std::thread::spawn(move || {
            if let Some(c) = connection() {
                let _ = c.call_method(Some(BUS_NAME), OBJECT_PATH, Some(CONTROL_IFACE), "Acionar", &(id, action));
            }
        });
    }
}

/// Fora do Linux (protótipo no Mac): os pedidos não fazem nada.
#[cfg(not(target_os = "linux"))]
pub mod client {
    pub fn dismiss(_id: u32) {}
    pub fn clear() {}
    pub fn invoke(_id: u32, _action: String) {}
}

/// Abre o servidor de notificações em segundo plano (área de trabalho, ao
/// entrar). Se já houver um, o novo vê o nome ocupado no D-Bus e sai.
pub fn spawn_server() {
    use std::os::unix::process::CommandExt;
    let _ = std::process::Command::new(crate::shell::session::own_exe())
        .arg(SERVER_ARG)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .map(|mut child| std::thread::spawn(move || child.wait()));
}

/// Liga a chave "Não perturbe" (calendário e Configurações): grava no
/// `notificacoes.conf`, que o servidor e a barra releem.
fn bind_do_not_disturb(n: &Notifications) {
    n.set_do_not_disturb(Config::load().do_not_disturb);
    n.on_set_do_not_disturb(|on| {
        let mut conf = Config::load();
        conf.do_not_disturb = on;
        if let Err(err) = conf.save() {
            eprintln!("kalango-shell: notificações: não gravei a escolha: {err}");
        }
    });
}

/// Mostra o histórico na lista do calendário e liga os botões dela.
fn install_list(ui: &AppWindow) -> Timer {
    let n = ui.global::<Notifications>();
    bind_do_not_disturb(&n);
    n.on_dismiss(|id| client::dismiss(id as u32));
    n.on_clear(client::clear);
    n.on_invoke(|id, action| client::invoke(id as u32, action.to_string()));

    // Relê quando o servidor muda a lista; a hora ("há 5 min") a cada 30 s.
    let weak = ui.as_weak();
    let mut seen: Option<SystemTime> = None;
    let mut refreshed = std::time::Instant::now();
    let refresh = move |force: bool, seen: &mut Option<SystemTime>, refreshed: &mut std::time::Instant| {
        let Some(ui) = weak.upgrade() else { return };
        let stamp = history_path().as_deref().and_then(modified);
        if force || stamp != *seen || refreshed.elapsed() >= Duration::from_secs(30) {
            *seen = stamp;
            *refreshed = std::time::Instant::now();
            ui.global::<Notifications>().set_items(items_model(&load_history()));
        }
    };
    refresh(true, &mut seen, &mut refreshed);
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(700), move || refresh(false, &mut seen, &mut refreshed));
    timer
}

/// Indicadores da barra: há notificações na lista (ponto ao lado do relógio)
/// e "Não perturbe" ligado (sino cortado).
fn install_bar(ui: &AppWindow) -> Timer {
    let weak = ui.as_weak();
    let mut stamps: (Option<SystemTime>, Option<SystemTime>) = (None, None);
    let mut first = true;
    let timer = Timer::default();
    let mut tick = move || {
        let Some(ui) = weak.upgrade() else { return };
        let now = (history_path().as_deref().and_then(modified), config_path().as_deref().and_then(modified));
        if !first && now == stamps {
            return;
        }
        first = false;
        stamps = now;
        let shell = ui.global::<Shell>();
        shell.set_notification_count(load_history().len() as i32);
        shell.set_do_not_disturb(Config::load().do_not_disturb);
    };
    tick();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), tick);
    timer
}

/// Página Configurações → Notificações: "Não perturbe" e o modo de cada app.
fn install_settings(ui: &AppWindow) -> Timer {
    let fill = |ui: &AppWindow| {
        let conf = Config::load();
        let mut apps = load_seen();
        apps.sort_by_key(|a| a.name.to_lowercase());
        let items: Vec<NotificationApp> = apps
            .iter()
            .map(|a| {
                let icon = load_icon(&a.icon);
                NotificationApp {
                    key: a.key.as_str().into(),
                    name: if a.name.is_empty() { a.key.as_str().into() } else { a.name.as_str().into() },
                    has_icon: icon.is_some(),
                    icon: icon.unwrap_or_default(),
                    mode: conf.mode(&a.key).index(),
                }
            })
            .collect();
        let n = ui.global::<Notifications>();
        n.set_do_not_disturb(conf.do_not_disturb);
        n.set_apps(ModelRc::from(Rc::new(VecModel::from(items))));
    };
    fill(ui);
    let n = ui.global::<Notifications>();
    bind_do_not_disturb(&n);
    let weak = ui.as_weak();
    n.on_set_app_mode(move |key: SharedString, mode| {
        let mut conf = Config::load();
        conf.set_mode(&key, AppMode::from_index(mode));
        if let Err(err) = conf.save() {
            eprintln!("kalango-shell: notificações: não gravei a escolha: {err}");
        }
        if let Some(ui) = weak.upgrade() {
            fill(&ui);
        }
    });
    // Apps novos aparecem na lista enquanto a página está aberta; o "Não
    // perturbe" mudado no calendário também.
    let weak = ui.as_weak();
    let mut stamps = (seen_apps_path().as_deref().and_then(modified), config_path().as_deref().and_then(modified));
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        let now = (seen_apps_path().as_deref().and_then(modified), config_path().as_deref().and_then(modified));
        if now != stamps {
            stamps = now;
            if let Some(ui) = weak.upgrade() {
                fill(&ui);
            }
        }
    });
    timer
}

/// Liga as notificações na janela do modo: a lista no calendário, os
/// indicadores na barra e a página nas Configurações.
pub fn install(ui: &AppWindow, mode: Mode) -> Vec<Timer> {
    let mut timers = Vec::new();
    match mode {
        Mode::Calendar => timers.push(install_list(ui)),
        Mode::Desktop => {
            timers.push(install_bar(ui));
            // Protótipo: o calendário é desenhado dentro da área de trabalho.
            if !crate::shell::session::is_native() {
                timers.push(install_list(ui));
            }
        }
        Mode::Settings => timers.push(install_settings(ui)),
        _ => {}
    }
    timers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exemplo() -> Notice {
        Notice {
            id: 7,
            time: 1_765_000_000,
            app_key: "org.mozilla.firefox".into(),
            app_name: "Firefox".into(),
            icon: "/usr/share/icons/x.svg".into(),
            summary: "Download concluído".into(),
            body: "arquivo\tcom tab\ne quebra \\ barra".into(),
            actions: vec![("default".into(), "Abrir".into()), ("show".into(), "Mostrar na pasta".into())],
            critical: true,
            entry: "/usr/share/applications/firefox.desktop".into(),
        }
    }

    #[test]
    fn historico_vai_e_volta() {
        let lista = vec![exemplo(), Notice { id: 3, summary: "só título".into(), ..Default::default() }];
        let texto = format_history(&lista);
        assert!(texto.starts_with(HISTORY_HEADER));
        assert_eq!(parse_history(&texto), lista);
        assert!(exemplo().has_default());
        // Linha estragada é ignorada, as outras continuam.
        let texto = format!("{texto}lixo\tsem campos\n");
        assert_eq!(parse_history(&texto).len(), 2);
    }

    #[test]
    fn tira_a_marcacao_do_corpo() {
        assert_eq!(plain_text("<b>Olá</b> &amp; <i>tchau</i>"), "Olá & tchau");
        assert_eq!(plain_text("a < b e c > d"), "a < b e c > d");
        assert_eq!(plain_text("<a href=\"https://x\">link</a>"), "link");
        assert_eq!(plain_text("linha 1<br/>linha 2"), "linha 1\nlinha 2");
        assert_eq!(plain_text("&#233;&#xE9;&lt;3 &naoexiste;"), "éé<3 &naoexiste;");
        assert_eq!(plain_text("um\n\n\n\ndois\n\n"), "um\n\ndois");
        assert_eq!(plain_text("sem\u{7}controle"), "semcontrole");
    }

    #[test]
    fn escolhas_por_app() {
        let mut conf = Config::parse("nao-perturbe=on\napp=thunderbird\tlista\napp=steam\tdesligado\napp=x\tquebrado\n");
        assert!(conf.do_not_disturb);
        assert_eq!(conf.mode("thunderbird"), AppMode::ListOnly);
        assert_eq!(conf.mode("steam"), AppMode::Off);
        assert_eq!(conf.mode("x"), AppMode::Banners);
        assert_eq!(conf.mode("outro"), AppMode::Banners);
        conf.set_mode("steam", AppMode::Banners);
        assert_eq!(conf.apps.len(), 1);
        assert_eq!(Config::parse(&conf.format()), conf);
        // Chave com tabulação não quebra o arquivo.
        conf.set_mode("app\tesquisito", AppMode::Off);
        assert_eq!(Config::parse(&conf.format()).mode("app\tesquisito"), AppMode::Off);
        for i in 0..3 {
            assert_eq!(AppMode::from_index(i).index(), i);
        }
    }

    #[test]
    fn apps_vistos() {
        let apps = vec![
            SeenApp { key: "firefox".into(), name: "Firefox".into(), icon: "/a.svg".into() },
            SeenApp { key: "notify-send".into(), name: String::new(), icon: String::new() },
        ];
        assert_eq!(parse_seen(&format_seen(&apps)), apps);
    }

    #[test]
    fn hora_curta() {
        let agora = 1_765_000_000;
        assert!(!when(agora - 10, agora).is_empty());
        assert!(when(agora - 300, agora).contains('5'));
        assert!(when(agora - 3 * 86_400, agora).chars().any(|c| c.is_ascii_digit()));
    }

    #[test]
    fn corta_texto() {
        assert_eq!(truncate("abc", 5), "abc");
        assert_eq!(truncate("abcdef", 4), "abc…");
    }
}
