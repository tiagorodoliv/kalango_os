//! O processo `kalango-shell --notificacoes`: o servidor de notificações da
//! sessão (`org.freedesktop.Notifications`, versão 1.2 da especificação).
//!
//! Os pedidos do D-Bus chegam numa thread do `zbus` e viram mensagens para a
//! thread principal, que é quem mexe no histórico e desenha os balões (o
//! Slint só roda numa thread). Os sinais de volta para os apps
//! (`NotificationClosed`, `ActionInvoked`) saem pela mesma conexão.
//!
//! Quem abre: a área de trabalho, ao entrar ([`super::spawn_server`]), e a
//! ativação do D-Bus (`/usr/share/dbus-1/services/org.kalango.Notificacoes.service`),
//! se ele não estiver rodando quando um app manda uma notificação. Se o nome
//! já tem dono (outro servidor aberto), sai. Também sai quando o binário é
//! atualizado: a próxima notificação abre o novo, e a lista continua (ela
//! fica num arquivo da sessão).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zbus::zvariant::{OwnedValue, Value};

use super::popup::Popup;
use super::{
    load_history, plain_text, truncate, write_atomic, AppMode, Config, Notice, SeenApp, BUS_NAME, MAX_HISTORY,
    OBJECT_PATH,
};
use crate::launcher::desktop;

/// Interface da especificação.
const SPEC_IFACE: &str = "org.freedesktop.Notifications";
/// Quantos balões ficam na tela ao mesmo tempo (o mais antigo sai).
const MAX_BANNERS: usize = 3;
/// Tempo do balão quando o app não diz (ou diz "o padrão do servidor").
const DEFAULT_BANNER: Duration = Duration::from_secs(6);
/// Depois que o mouse sai de cima dos balões, quanto falta para os que já
/// tinham passado do tempo sumirem.
const AFTER_HOVER: Duration = Duration::from_millis(2500);

/// Motivos do `NotificationClosed` (especificação).
#[derive(Clone, Copy)]
#[repr(u32)]
enum Closed {
    Expired = 1,
    Dismissed = 2,
    ByApp = 3,
}

/// Notificação como chegou pelo D-Bus (o trabalho pesado, como achar o
/// ícone, fica para a thread principal).
pub struct Incoming {
    pub id: u32,
    pub app_name: String,
    pub app_icon: String,
    pub summary: String,
    pub body: String,
    pub actions: Vec<String>,
    pub urgency: u8,
    pub desktop_entry: String,
    pub image_path: String,
    /// Imagem enviada em pixels (`image-data`): largura, altura, bytes por
    /// linha, tem alfa, canais, pixels.
    pub image: Option<(i32, i32, i32, bool, i32, Vec<u8>)>,
    pub transient: bool,
    pub resident: bool,
    pub expire_timeout: i32,
}

/// Mensagens para a thread principal.
pub enum Msg {
    Notify(Box<Incoming>),
    /// `CloseNotification` (o app fechou).
    CloseByApp(u32),
    /// A pessoa dispensou (×, na lista ou no balão).
    Dismiss(u32),
    /// A pessoa limpou a lista.
    Clear,
    /// A pessoa clicou numa ação (ou no corpo: "default").
    Invoke(u32, String),
    /// Chegou algo do Wayland (os balões têm eventos para tratar).
    Wayland,
}

// ---------------------------------------------------------------- D-Bus

/// `org.freedesktop.Notifications`.
struct Spec {
    tx: Sender<Msg>,
    next_id: Arc<AtomicU32>,
}

/// Texto de uma dica do tipo string.
fn hint_str(hints: &HashMap<String, OwnedValue>, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|k| hints.get(*k).and_then(|v| v.downcast_ref::<&str>().ok().map(str::to_string)))
        .unwrap_or_default()
}

fn hint_bool(hints: &HashMap<String, OwnedValue>, key: &str) -> bool {
    hints.get(key).and_then(|v| v.downcast_ref::<bool>().ok()).unwrap_or(false)
}

/// Urgência: byte pela especificação; alguns apps mandam inteiro.
fn hint_urgency(hints: &HashMap<String, OwnedValue>) -> u8 {
    let Some(v) = hints.get("urgency") else { return 1 };
    v.downcast_ref::<u8>()
        .ok()
        .or_else(|| v.downcast_ref::<u32>().ok().map(|u| u.min(2) as u8))
        .or_else(|| v.downcast_ref::<i32>().ok().map(|i| i.clamp(0, 2) as u8))
        .unwrap_or(1)
}

/// Imagem em pixels (`image-data`, ou os nomes antigos `image_data` e `icon_data`).
fn hint_image(hints: &HashMap<String, OwnedValue>) -> Option<(i32, i32, i32, bool, i32, Vec<u8>)> {
    let v = ["image-data", "image_data", "icon_data"].iter().find_map(|k| hints.get(*k))?;
    let value: Value = v.try_clone().ok()?.into();
    let (w, h, stride, alpha, bits, channels, data): (i32, i32, i32, bool, i32, i32, Vec<u8>) =
        value.try_into().ok()?;
    (bits == 8 && (channels == 3 || channels == 4)).then_some((w, h, stride, alpha, channels, data))
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Spec {
    /// O que este servidor sabe fazer. Sem `body-markup`: o texto aparece
    /// limpo (a marcação que chegar mesmo assim é tirada).
    fn get_capabilities(&self) -> Vec<String> {
        ["actions", "body", "icon-static", "persistence"].iter().map(|s| s.to_string()).collect()
    }

    /// Recebe uma notificação e devolve o número dela.
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        // Pela especificação, substituir devolve o mesmo número.
        let id = if replaces_id != 0 { replaces_id } else { self.next_id.fetch_add(1, Ordering::Relaxed) };
        let incoming = Incoming {
            id,
            app_name,
            app_icon,
            summary,
            body,
            actions,
            urgency: hint_urgency(&hints),
            desktop_entry: hint_str(&hints, &["desktop-entry"]),
            image_path: hint_str(&hints, &["image-path", "image_path"]),
            image: hint_image(&hints),
            transient: hint_bool(&hints, "transient"),
            resident: hint_bool(&hints, "resident"),
            expire_timeout,
        };
        let _ = self.tx.send(Msg::Notify(Box::new(incoming)));
        id
    }

    /// O app fecha a notificação dele.
    fn close_notification(&self, id: u32) {
        let _ = self.tx.send(Msg::CloseByApp(id));
    }

    #[zbus(out_args("name", "vendor", "version", "spec_version"))]
    fn get_server_information(&self) -> (String, String, String, String) {
        ("KalangOS".into(), "KalangOS".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

/// `org.kalango.Notificacoes`: pedidos da lista do calendário.
struct Control {
    tx: Sender<Msg>,
}

#[zbus::interface(name = "org.kalango.Notificacoes")]
impl Control {
    fn fechar(&self, id: u32) {
        let _ = self.tx.send(Msg::Dismiss(id));
    }

    fn limpar(&self) {
        let _ = self.tx.send(Msg::Clear);
    }

    fn acionar(&self, id: u32, acao: String) {
        let _ = self.tx.send(Msg::Invoke(id, acao));
    }
}

// ---------------------------------------------------------------- servidor

/// Balão na tela.
struct Banner {
    id: u32,
    /// Quando some (`None` = só some quando a pessoa fecha: críticas).
    until: Option<Instant>,
}

struct Daemon {
    dbus: zbus::blocking::Connection,
    history: Vec<Notice>,
    /// Notificações `transient` (saem da lista quando o balão some).
    transient: Vec<u32>,
    /// Notificações `resident` (continuam depois de uma ação).
    resident: Vec<u32>,
    /// Pediram tempo próprio (`expire_timeout` > 0): ao sumir o balão o app
    /// recebe "expirou".
    timed: Vec<u32>,
    banners: Vec<Banner>,
    config: Config,
    config_stamp: Option<std::time::SystemTime>,
    seen: Vec<SeenApp>,
    popup: Option<Popup>,
}

impl Daemon {
    fn emit_closed(&self, id: u32, reason: Closed) {
        let _ = self.dbus.emit_signal(
            None::<zbus::names::BusName>,
            OBJECT_PATH,
            SPEC_IFACE,
            "NotificationClosed",
            &(id, reason as u32),
        );
    }

    fn emit_action(&self, id: u32, action: &str) {
        let _ = self.dbus.emit_signal(None::<zbus::names::BusName>, OBJECT_PATH, SPEC_IFACE, "ActionInvoked", &(id, action));
    }

    /// Relê o `notificacoes.conf` se mudou (Configurações ou calendário).
    fn reload_config(&mut self) {
        let stamp = super::config_path().as_deref().and_then(super::modified);
        if stamp != self.config_stamp {
            self.config_stamp = stamp;
            self.config = Config::load();
        }
    }

    fn save_history(&self) {
        if let Some(path) = super::history_path() {
            if let Err(err) = write_atomic(&path, &super::format_history(&self.history)) {
                eprintln!("kalango-shell: notificações: {}: {err}", path.display());
            }
        }
    }

    /// Tira a notificação de tudo (lista, balões) e apaga a imagem dela.
    fn forget(&mut self, id: u32) -> bool {
        let before = self.history.len() + self.banners.len();
        if let Some(n) = self.history.iter().find(|n| n.id == id) {
            if is_own_image(&n.icon) {
                let _ = std::fs::remove_file(&n.icon);
            }
        }
        self.history.retain(|n| n.id != id);
        self.banners.retain(|b| b.id != id);
        self.transient.retain(|t| *t != id);
        self.resident.retain(|t| *t != id);
        self.timed.retain(|t| *t != id);
        before != self.history.len() + self.banners.len()
    }

    /// Anota o app na lista das Configurações (nome e ícone atualizados).
    fn remember_app(&mut self, key: &str, name: &str, icon: &str) {
        let entry = SeenApp { key: key.into(), name: name.into(), icon: icon.into() };
        if self.seen.iter().any(|a| *a == entry) {
            return;
        }
        self.seen.retain(|a| a.key != key);
        self.seen.push(entry);
        if let Some(path) = super::seen_apps_path() {
            let _ = write_atomic(&path, &super::format_seen(&self.seen));
        }
    }

    fn notify(&mut self, inc: Incoming) {
        self.reload_config();
        let app = find_app(&inc.desktop_entry, &inc.app_name);
        let key = if !inc.desktop_entry.is_empty() {
            inc.desktop_entry.trim_end_matches(".desktop").to_string()
        } else if !inc.app_name.is_empty() {
            inc.app_name.clone()
        } else {
            "?".into()
        };
        let app_name = app.as_ref().map(|a| a.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| inc.app_name.clone());
        let app_icon_file = app
            .as_ref()
            .and_then(|a| desktop::find_icon(&a.icon, &desktop::data_dirs()))
            .or_else(|| icon_file(&inc.app_icon))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.remember_app(&key, &app_name, &app_icon_file);

        let mode = self.config.mode(&key);
        if mode == AppMode::Off {
            return;
        }
        // Imagem da notificação: a enviada em pixels, a do caminho, o ícone
        // pedido pelo app e, por fim, o do próprio app.
        let icon = inc
            .image
            .as_ref()
            .and_then(|img| save_image(inc.id, img))
            .or_else(|| icon_file(&inc.image_path))
            .or_else(|| icon_file(&inc.app_icon))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or(app_icon_file);
        let mut actions = Vec::new();
        for pair in inc.actions.chunks(2) {
            if let [k, l] = pair {
                actions.push((k.clone(), truncate(&plain_text(l), 40)));
            }
        }
        let notice = Notice {
            id: inc.id,
            time: super::now_secs(),
            app_key: key,
            app_name,
            icon,
            summary: truncate(&plain_text(&inc.summary).replace('\n', " "), 200),
            body: truncate(&plain_text(&inc.body), 1200),
            actions,
            critical: inc.urgency >= 2,
            entry: app.map(|a| a.path.to_string_lossy().into_owned()).unwrap_or_default(),
        };

        // Substituição: a antiga sai (a imagem nova já foi gravada por cima).
        let old_icon = self.history.iter().find(|n| n.id == inc.id).map(|n| n.icon.clone());
        if let Some(old) = old_icon.filter(|i| *i != notice.icon && is_own_image(i)) {
            let _ = std::fs::remove_file(old);
        }
        self.history.retain(|n| n.id != inc.id);
        self.banners.retain(|b| b.id != inc.id);
        for list in [&mut self.transient, &mut self.resident, &mut self.timed] {
            list.retain(|t| *t != inc.id);
        }
        if inc.transient {
            self.transient.push(inc.id);
        }
        if inc.resident {
            self.resident.push(inc.id);
        }
        if inc.expire_timeout > 0 {
            self.timed.push(inc.id);
        }
        let critical = notice.critical;
        self.history.insert(0, notice);
        while self.history.len() > MAX_HISTORY {
            // A mais antiga que não esteja num balão crítico.
            let last = self.history.iter().rposition(|n| !n.critical).unwrap_or(self.history.len() - 1);
            {
                let old = self.history.remove(last);
                if is_own_image(&old.icon) {
                    let _ = std::fs::remove_file(&old.icon);
                }
            }
        }

        // Balão: com "Não perturbe", só as críticas; "só na lista", nunca.
        let show = mode == AppMode::Banners && (!self.config.do_not_disturb || critical);
        if show {
            let until = if critical {
                None
            } else if inc.expire_timeout > 0 {
                Some(Instant::now() + Duration::from_millis(inc.expire_timeout.clamp(2000, 30_000) as u64))
            } else {
                Some(Instant::now() + DEFAULT_BANNER)
            };
            self.banners.insert(0, Banner { id: inc.id, until });
            // As críticas (como "estão vendo esta tela") não cedem a vez.
            while self.banners.len() > MAX_BANNERS {
                let critical = |b: &Banner| self.history.iter().any(|n| n.id == b.id && n.critical);
                let last = self.banners.iter().rposition(|b| !critical(b)).unwrap_or(self.banners.len() - 1);
                self.banners.remove(last);
            }
        } else if inc.transient {
            // Passageira e sem balão: não fica nem na lista.
            self.forget(inc.id);
        }
        self.save_history();
        self.redraw();
    }

    /// Ação escolhida pela pessoa (botão, ou o corpo = "default").
    fn invoke(&mut self, id: u32, action: &str) {
        let Some(n) = self.history.iter().find(|n| n.id == id).cloned() else {
            return;
        };
        if n.actions.iter().any(|(k, _)| k == action) {
            self.emit_action(id, action);
        } else if !n.entry.is_empty() {
            // Sem ação: abre (ou traz) o app, como o GNOME faz.
            let id = format!("{}{}", desktop::ID_PREFIX, n.entry);
            crate::shell::session::open(&id);
        }
        if !self.resident.contains(&id) {
            self.forget(id);
            self.emit_closed(id, Closed::Dismissed);
            self.save_history();
        }
        self.redraw();
    }

    /// Balões que já passaram do tempo (o mouse em cima segura todos).
    fn expire(&mut self) {
        let hovered = self.popup.as_ref().is_some_and(|p| p.hovered());
        if hovered {
            return;
        }
        let now = Instant::now();
        let gone: Vec<u32> = self.banners.iter().filter(|b| b.until.is_some_and(|t| t <= now)).map(|b| b.id).collect();
        if gone.is_empty() {
            return;
        }
        self.banners.retain(|b| !gone.contains(&b.id));
        let mut changed = false;
        for id in gone {
            if self.timed.contains(&id) {
                self.emit_closed(id, Closed::Expired);
            }
            if self.transient.contains(&id) {
                changed |= self.forget(id);
            }
        }
        if changed {
            self.save_history();
        }
        self.redraw();
    }

    /// O mouse saiu de cima dos balões: os vencidos ganham um respiro.
    fn after_hover(&mut self) {
        let min = Instant::now() + AFTER_HOVER;
        for b in &mut self.banners {
            if let Some(t) = b.until.as_mut() {
                if *t < min {
                    *t = min;
                }
            }
        }
    }

    fn redraw(&mut self) {
        let shown: Vec<Notice> =
            self.banners.iter().filter_map(|b| self.history.iter().find(|n| n.id == b.id).cloned()).collect();
        // Balão de notificação que saiu da lista (limite de 50): sai também.
        self.banners.retain(|b| shown.iter().any(|n| n.id == b.id));
        if let Some(popup) = &mut self.popup {
            popup.show(&shown);
        }
    }

    /// Próximo momento em que algum balão vence.
    fn next_deadline(&self) -> Option<Instant> {
        self.banners.iter().filter_map(|b| b.until).min()
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Notify(inc) => self.notify(*inc),
            Msg::CloseByApp(id) => {
                if self.forget(id) {
                    self.save_history();
                    self.redraw();
                }
                self.emit_closed(id, Closed::ByApp);
            }
            Msg::Dismiss(id) => {
                if self.forget(id) {
                    self.save_history();
                    self.redraw();
                }
                self.emit_closed(id, Closed::Dismissed);
            }
            Msg::Clear => {
                let ids: Vec<u32> = self.history.iter().map(|n| n.id).collect();
                for id in &ids {
                    self.forget(*id);
                }
                self.save_history();
                self.redraw();
                for id in ids {
                    self.emit_closed(id, Closed::Dismissed);
                }
            }
            Msg::Invoke(id, action) => self.invoke(id, &action),
            Msg::Wayland => {
                let Some(popup) = &mut self.popup else { return };
                let was_hovered = popup.hovered();
                let requests = popup.dispatch();
                if was_hovered && !popup.hovered() {
                    self.after_hover();
                }
                for (id, action) in requests {
                    match action {
                        Some(action) => self.invoke(id, &action),
                        None => self.handle(Msg::Dismiss(id)),
                    }
                }
            }
        }
    }
}

/// A imagem foi gravada por este servidor (na pasta da sessão) e pode ser apagada.
fn is_own_image(path: &str) -> bool {
    super::runtime_dir().is_some_and(|d| Path::new(path).starts_with(d))
}

/// Arquivo de um ícone dado como nome do tema, caminho ou `file://`.
fn icon_file(icon: &str) -> Option<PathBuf> {
    let icon = icon.trim();
    if icon.is_empty() {
        return None;
    }
    let icon = icon.strip_prefix("file://").unwrap_or(icon);
    if icon.starts_with('/') {
        let p = PathBuf::from(icon);
        return p.is_file().then_some(p);
    }
    desktop::find_icon(icon, &desktop::data_dirs())
}

/// O `.desktop` do app: pelo `desktop-entry` que ele mandou ou, sem ele,
/// pelo nome (`notify-send -a firefox`).
fn find_app(entry: &str, app_name: &str) -> Option<desktop::DesktopApp> {
    let mut names: Vec<String> = Vec::new();
    for n in [entry, app_name] {
        let n = n.trim().trim_end_matches(".desktop");
        if n.is_empty() || n.contains('/') {
            continue;
        }
        names.push(n.to_string());
        names.push(n.to_lowercase());
    }
    names.dedup();
    for dir in desktop::data_dirs() {
        for name in &names {
            let path = dir.join("applications").join(format!("{name}.desktop"));
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Some(app) = desktop::parse(&path, &text) {
                    return Some(app);
                }
            }
        }
    }
    None
}

/// Grava a imagem enviada em pixels como PNG (até 128 px) na pasta da sessão.
fn save_image(id: u32, (w, h, stride, alpha, channels, data): &(i32, i32, i32, bool, i32, Vec<u8>)) -> Option<PathBuf> {
    let (w, h, stride, channels) = (*w as usize, *h as usize, *stride as usize, *channels as usize);
    if w == 0 || h == 0 || w > 4096 || h > 4096 || stride < w * channels || data.len() < stride * (h - 1) + w * channels {
        return None;
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = &data[y * stride..y * stride + w * channels];
        for px in row.chunks(channels) {
            rgba.extend_from_slice(&[px[0], px[1], px[2], if *alpha && channels == 4 { px[3] } else { 255 }]);
        }
    }
    let img = image::RgbaImage::from_raw(w as u32, h as u32, rgba)?;
    let img = if w > 128 || h > 128 { image::imageops::thumbnail(&img, 128, (128 * h / w.max(1)).max(1) as u32) } else { img };
    let dir = super::runtime_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("{id}.png"));
    img.save(&path).ok()?;
    Some(path)
}

/// Roda o servidor até a sessão acabar (ou o binário ser atualizado).
pub fn run() {
    // Pasta da sessão só da pessoa (as imagens podem ter conteúdo privado).
    if let Some(dir) = super::runtime_dir() {
        use std::os::unix::fs::DirBuilderExt;
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
    }
    let history = load_history();
    // Números novos depois dos que já estão na lista (servidor reaberto).
    let next_id = Arc::new(AtomicU32::new(history.iter().map(|n| n.id).max().unwrap_or(0) + 1));
    let (tx, rx): (Sender<Msg>, Receiver<Msg>) = mpsc::channel();

    let dbus = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.serve_at(OBJECT_PATH, Spec { tx: tx.clone(), next_id }))
        .and_then(|b| b.serve_at(OBJECT_PATH, Control { tx: tx.clone() }))
        .and_then(|b| b.name(BUS_NAME))
        .and_then(|b| b.build());
    let dbus = match dbus {
        Ok(c) => c,
        Err(err) => {
            // Nome ocupado: outro servidor (o nosso ou outro programa) já atende.
            eprintln!("kalango-shell: notificações: não abri o servidor ({BUS_NAME}): {err}");
            return;
        }
    };

    let popup = Popup::new(tx.clone());
    if popup.is_none() {
        eprintln!("kalango-shell: notificações: sem Wayland/layer-shell; só a lista");
    }
    let mut d = Daemon {
        dbus,
        history,
        transient: Vec::new(),
        resident: Vec::new(),
        timed: Vec::new(),
        banners: Vec::new(),
        config: Config::load(),
        config_stamp: super::config_path().as_deref().and_then(super::modified),
        seen: super::load_seen(),
        popup,
    };
    // Lista sem dono (servidor anterior caiu): regrava para limpar arquivos velhos.
    d.save_history();
    eprintln!("kalango-shell: notificações: servidor aberto");

    let mut last_update_check = Instant::now();
    loop {
        let wait = d
            .next_deadline()
            .map_or(Duration::from_secs(5), |t| t.saturating_duration_since(Instant::now()).max(Duration::from_millis(50)))
            .min(Duration::from_secs(5));
        match rx.recv_timeout(wait) {
            Ok(msg) => d.handle(msg),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        // Mensagens que chegaram juntas.
        while let Ok(msg) = rx.try_recv() {
            d.handle(msg);
        }
        d.expire();
        if d.popup.as_ref().is_some_and(|p| p.closed()) {
            // O compositor fechou a conexão: a sessão acabou.
            break;
        }
        if last_update_check.elapsed() >= Duration::from_secs(5) {
            last_update_check = Instant::now();
            // Atualização instalada: sai quando não há balão na tela; a
            // próxima notificação abre o servidor novo pela ativação do D-Bus.
            if d.banners.is_empty() && crate::shell::update::exe_replaced() {
                eprintln!("kalango-shell: notificações: binário atualizado; saindo");
                break;
            }
        }
    }
}
