//! A `kalango-link` para os apps, por quatro funções C.
//!
//! - [`kl_call`]: um pedido em JSON (`{"op": ...}`) e a resposta. Pode demorar
//!   (rede, pessoa): chamar fora da thread da interface;
//! - [`kl_listen`]: passa a receber os avisos; quem recebia antes para;
//! - [`kl_next_event`]: espera o próximo aviso (`{"e": ...}`);
//! - [`kl_free`]: libera os textos devolvidos.
//!
//! No Android há também `Core.leave()`: a tela do app foi destruída.
//!
//! A resposta é `{"ok": valor}` ou `{"error": código, "detail": texto}`; os
//! códigos estão em [`code`]. O estado é um por processo.

use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, CStr, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use kalango_link::channel::PERSON_TIMEOUT;
use kalango_link::invite::Invite;
use kalango_link::message::{DeviceKind, Platform, Reason, Text};
use kalango_link::names;
use kalango_link::node::{Handler, Node};
use kalango_link::peers::Peer;
#[cfg(unix)]
use kalango_link::screen;
use kalango_link::session::{CancelToken, Session};
use kalango_link::transfer::Incoming;
use kalango_link::{Error, Result};
use serde_json::{json, Value};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

struct App {
    node: Node,
    downloads: PathBuf,
}

static APP: OnceLock<App> = OnceLock::new();

/// Avisos esperando o app. O Android recria a tela sem encerrar o processo:
/// só o último [`kl_listen`] recebe, senão a escuta da tela antiga ficaria
/// com avisos que a nova precisa (o número de parear).
struct Events {
    waiting: Mutex<(u32, VecDeque<Value>)>,
    arrived: Condvar,
}

impl Events {
    const fn new() -> Self {
        Self { waiting: Mutex::new((0, VecDeque::new())), arrived: Condvar::new() }
    }

    fn push(&self, event: Value) {
        lock(&self.waiting).1.push_back(event);
        self.arrived.notify_all();
    }

    fn listen(&self) -> u32 {
        let mut waiting = lock(&self.waiting);
        waiting.0 = waiting.0.wrapping_add(1);
        self.arrived.notify_all();
        waiting.0
    }

    /// O próximo aviso, ou `{"e":"stop"}` para quem não é mais o ouvinte.
    fn next(&self, listener: u32, timeout: Duration) -> Option<Value> {
        let (mut waiting, _) = self
            .arrived
            .wait_timeout_while(lock(&self.waiting), timeout, |w| w.0 == listener && w.1.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        if waiting.0 != listener {
            return Some(json!({ "e": "stop" }));
        }
        waiting.1.pop_front()
    }
}

static EVENTS: Events = Events::new();
/// A tela do app foi destruída e o processo continuou (a Acessibilidade do
/// Android o segura). Ninguém responderia a um pedido: sem conexões, o outro
/// aparelho diz "fora de alcance" em vez de esperar.
static LEFT: AtomicBool = AtomicBool::new(false);
/// Perguntas na tela esperando a resposta da pessoa.
static QUESTIONS: LazyLock<Mutex<HashMap<String, Sender<bool>>>> = LazyLock::new(Mutex::default);
/// Envios e recebimentos que podem ser cancelados.
static TRANSFERS: LazyLock<Mutex<HashMap<String, CancelToken>>> = LazyLock::new(Mutex::default);

/// Tela deste aparelho: `(pedido, para encerrar)` de quem a vê ou pediu. Uma por vez.
#[cfg(unix)]
static SHOWING: Mutex<Option<(String, CancelToken)>> = Mutex::new(None);
/// Resposta a um pedido da tela: a ligação com a captura e se pode controlar.
#[cfg(unix)]
type ScreenAnswer = Option<screen::Grant>;
#[cfg(unix)]
static SCREEN_ANSWER: Mutex<Option<Sender<ScreenAnswer>>> = Mutex::new(None);

fn emit(event: Value) {
    EVENTS.push(event);
}

/// Mostra uma pergunta e espera a resposta (`{"op":"answer"}`). Desistência do
/// outro lado (`cancel`), prazo ou app fechado contam como não.
fn ask(id: &str, event: Value, cancel: Option<&CancelToken>) -> bool {
    let (tx, rx) = channel();
    lock(&QUESTIONS).insert(id.into(), tx);
    emit(event);
    let mut waited = Duration::ZERO;
    let step = Duration::from_millis(200);
    let answer = loop {
        match rx.recv_timeout(step) {
            Ok(answer) => break answer,
            Err(_) if waited < PERSON_TIMEOUT && !cancel.is_some_and(CancelToken::is_cancelled) => waited += step,
            Err(_) => break false,
        }
    };
    lock(&QUESTIONS).remove(id);
    emit(json!({ "e": "question-closed", "id": id }));
    answer
}

fn peer_json(p: &Peer) -> Value {
    json!({
        "id": p.id(), "name": p.name, "kind": p.kind, "platform": p.platform, "mine": p.mine,
        "address": p.address, "seenAt": p.seen_at,
    })
}

struct AppHandler;

impl Handler for AppHandler {
    /// O app não abre a janela de parear: só ele liga. Fica recusado por garantia.
    fn confirm_pairing(&self, _: &str, _: &str) -> bool {
        false
    }
    fn connected(&self, session: &Session) {
        // A ligação começou antes de a tela ser destruída.
        if LEFT.load(Ordering::SeqCst) {
            return session.close();
        }
        emit(json!({ "e": "connected", "peer": session.peer().id() }));
    }
    fn disconnected(&self, peer: &Peer) {
        // Pode haver outra sessão mais nova com ele.
        let still = APP.get().is_some_and(|a| a.node.session(&peer.id()).is_some());
        if !still {
            emit(json!({ "e": "disconnected", "peer": peer.id() }));
        }
    }
    fn forgotten(&self, peer: &Peer) {
        emit(json!({ "e": "forgotten", "peer": peer.id() }));
    }
    fn text(&self, from: &Peer, text: &Text) {
        emit(json!({ "e": "text", "peer": from.id(), "id": text.id, "body": text.body, "time": text.time }));
    }
    fn offer(&self, from: &Peer, offer: &Incoming) -> std::result::Result<PathBuf, Reason> {
        let app = APP.get().ok_or(Reason::Other)?;
        lock(&TRANSFERS).insert(offer.id.clone(), offer.cancel.clone());
        let files: Vec<_> = offer
            .files
            .iter()
            .map(|f| json!({ "name": f.name, "size": f.size, "runsCode": names::runs_code(&f.name) }))
            .collect();
        let event = json!({
            "e": "offer", "peer": from.id(), "id": offer.id, "files": files, "total": offer.total, "ask": !from.mine,
        });
        if from.mine {
            emit(event);
        } else if !ask(&offer.id, event, Some(&offer.cancel)) {
            return Err(Reason::Declined);
        }
        // Pasta por oferta: o app a esvazia para os Downloads do sistema.
        Ok(app.downloads.join(&offer.id))
    }
    fn progress(&self, from: &Peer, offer: &Incoming, done: u64) {
        progress(&from.id(), &offer.id, done, offer.total);
    }
    fn finished(&self, from: &Peer, offer: &Incoming, saved: &[PathBuf], result: &Result<()>) {
        lock(&TRANSFERS).remove(&offer.id);
        emit(json!({
            "e": "received", "peer": from.id(), "id": offer.id, "saved": saved, "files": offer.files.len(),
            "error": result.as_ref().err().map(code),
        }));
    }

    /// O app pergunta à pessoa, liga a captura e responde com `screen-answer`.
    #[cfg(unix)]
    fn screen(&self, from: &Peer, ask: &screen::Ask) -> std::result::Result<screen::Grant, Reason> {
        {
            let mut showing = lock(&SHOWING);
            if showing.is_some() {
                return Err(Reason::Busy);
            }
            *showing = Some((ask.id.clone(), ask.cancel.clone()));
        }
        let (tx, rx) = channel();
        *lock(&SCREEN_ANSWER) = Some(tx);
        emit(json!({ "e": "screen-ask", "peer": from.id(), "id": ask.id, "control": ask.control }));
        let start = std::time::Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(Some(grant)) => return Ok(grant),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if ask.cancel.is_cancelled() => return Err(Reason::Declined),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if start.elapsed() < PERSON_TIMEOUT => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Err(Reason::Expired),
                _ => return Err(Reason::Declined),
            }
        }
    }

    #[cfg(unix)]
    fn screen_ended(&self, from: &Peer, ask: &screen::Ask, _: &Result<()>) {
        let mut showing = lock(&SHOWING);
        if showing.as_ref().is_some_and(|(id, _)| *id == ask.id) {
            *showing = None;
            *lock(&SCREEN_ANSWER) = None;
            drop(showing);
            emit(json!({ "e": "screen-ended", "peer": from.id(), "id": ask.id }));
            if LEFT.load(Ordering::SeqCst) {
                close_sessions();
            }
        }
    }
}

fn close_sessions() {
    if let Some(app) = APP.get() {
        app.node.close_sessions();
    }
}

/// A tela do app foi destruída: para a escuta dela e encerra as conexões. Com
/// este celular sendo mostrado (há o aviso com "Parar"), só no fim da sessão.
#[cfg(target_os = "android")]
fn leave() {
    LEFT.store(true, Ordering::SeqCst);
    EVENTS.listen();
    let shown = lock(&SHOWING).is_some() && lock(&SCREEN_ANSWER).is_none();
    if !shown {
        close_sessions();
    }
}

/// O descritor passado pelo app, agora deste lado.
#[cfg(unix)]
fn take_fd(request: &Value) -> Result<std::os::unix::net::UnixStream> {
    use std::os::fd::{FromRawFd, OwnedFd};
    let fd = request["fd"].as_i64().and_then(|n| i32::try_from(n).ok()).filter(|n| *n > 2).ok_or_else(|| bad("fd"))?;
    // SAFETY: o app o soltou (`detachFd`) só para esta chamada, e não o usa mais.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) }.into())
}

/// Avisa o andamento só quando o percentual muda (um aviso por pedaço de
/// 64 KB afogaria a interface).
fn progress(peer: &str, id: &str, done: u64, total: u64) {
    static LAST: LazyLock<Mutex<HashMap<String, u128>>> = LazyLock::new(Mutex::default);
    let percent = u128::from(done) * 100 / u128::from(total.max(1));
    let mut last = lock(&LAST);
    if last.insert(id.into(), percent) == Some(percent) {
        return;
    }
    if percent >= 100 {
        last.remove(id);
    }
    emit(json!({ "e": "progress", "peer": peer, "id": id, "done": done, "total": total }));
}

/// Código do erro, traduzido em texto pelo app.
fn code(e: &Error) -> &'static str {
    match e {
        Error::Io(_) => "network",
        Error::Crypto(_) => "version",
        Error::Protocol(_) => "protocol",
        Error::NotPaired => "not-paired",
        Error::Cancelled => "cancelled",
        Error::Timeout => "timeout",
        Error::Closed => "closed",
        Error::Refused(reason) => match reason {
            Reason::Declined => "declined",
            Reason::Expired => "timeout",
            Reason::Locked => "locked",
            Reason::NoSpace => "no-space",
            Reason::Busy => "busy",
            Reason::TooMuch => "too-much",
            Reason::NotPairing => "not-pairing",
            Reason::NotMine => "not-mine",
            Reason::Other => "refused",
        },
    }
}

fn bad(what: &str) -> Error {
    Error::Protocol(format!("pedido sem {what}"))
}

fn run(request: &Value) -> Result<Value> {
    let get = |key: &'static str| request[key].as_str().ok_or_else(|| bad(key));
    let op = get("op")?;
    if op == "open" {
        LEFT.store(false, Ordering::SeqCst);
        if APP.get().is_none() {
            let platform = serde_json::from_value(request["platform"].clone()).unwrap_or(Platform::Unknown);
            let node = Node::open(&PathBuf::from(get("dir")?), get("name")?, DeviceKind::Phone, platform)?;
            // Corrida entre duas aberturas: fica a primeira.
            let _ = APP.set(App { node, downloads: get("downloads")?.into() });
        }
        return Ok(Value::Null);
    }
    let node = &APP.get().ok_or_else(|| bad("open"))?.node;
    // Quem controla esta tela não decide quem mais entra.
    #[cfg(unix)]
    if matches!(op, "mine" | "pair-code" | "pair-invite") && lock(&SHOWING).is_some() {
        return Err(Error::Refused(Reason::Busy));
    }
    let session = || node.session(get("peer")?).ok_or(Error::Closed);
    match op {
        "peers" => Ok(node
            .peers()
            .list()?
            .iter()
            .map(|p| {
                let mut v = peer_json(p);
                let session = node.session(&p.id());
                v["connected"] = session.is_some().into();
                v["screen"] = session.is_some_and(|s| s.supports("screen")).into();
                v
            })
            .collect()),
        "pair-code" => node
            .pair_with_code(get("address")?, |name, code| {
                ask("pairing", json!({ "e": "code", "id": "pairing", "name": name, "code": code }), None)
            })
            .map(|p| peer_json(&p)),
        "read-invite" => Ok(json!({ "name": Invite::parse(get("url")?)?.name })),
        "pair-invite" => node.pair_with_invite(&Invite::parse(get("url")?)?).map(|p| peer_json(&p)),
        "answer" => {
            if let Some(question) = lock(&QUESTIONS).remove(get("id")?) {
                let _ = question.send(request["yes"] == true);
            }
            Ok(Value::Null)
        }
        "connect" => {
            let peer = get("peer")?;
            if node.session(peer).is_none() {
                node.connect(get("address")?, peer, &(Arc::new(AppHandler) as Arc<dyn Handler>))?;
            }
            Ok(Value::Null)
        }
        // O app voltou para a tela: o Android pode ter cortado as conexões sem
        // avisar. Encerra as que não respondem.
        "check" => {
            std::thread::scope(|scope| {
                for peer in node.peers().list().unwrap_or_default() {
                    scope.spawn(move || node.live_session(&peer.id()));
                }
            });
            Ok(Value::Null)
        }
        "disconnect" => {
            if let Ok(s) = session() {
                s.close();
            }
            Ok(Value::Null)
        }
        "text" => {
            let time = request["time"].as_u64().ok_or_else(|| bad("time"))?;
            let text = Text { id: get("id")?.into(), body: get("body")?.into(), time };
            session()?.send_text(&text).map(|()| Value::Null)
        }
        "send" => {
            let paths: Vec<PathBuf> =
                serde_json::from_value(request["paths"].clone()).map_err(|_| bad("paths"))?;
            let (peer, id, cancel) = (get("peer")?, get("id")?, CancelToken::default());
            let session = session()?;
            lock(&TRANSFERS).insert(id.into(), cancel.clone());
            let result = session.send_files(&paths, &cancel, |done, total| progress(peer, id, done, total));
            lock(&TRANSFERS).remove(id);
            result.map(|()| Value::Null)
        }
        // A ligação (`fd`) recebe o vídeo e manda os toques: ver `kalango_link::screen`.
        #[cfg(unix)]
        "screen-view" => {
            let local = take_fd(request)?;
            let (id, cancel) = (get("id")?, CancelToken::default());
            let session = node.live_session(get("peer")?).ok_or(Error::Closed)?;
            lock(&TRANSFERS).insert(id.into(), cancel.clone());
            let result = session.view_screen(request["control"] == true, &cancel, &local);
            lock(&TRANSFERS).remove(id);
            result.map(|()| Value::Null)
        }
        // Sem `fd`: a pessoa recusou.
        #[cfg(unix)]
        "screen-answer" => {
            let grant = if request["fd"].is_null() {
                None
            } else {
                Some(screen::Grant { control: request["control"] == true, local: take_fd(request)? })
            };
            let current = lock(&SHOWING).as_ref().is_some_and(|(id, _)| *id == request["id"]);
            if let Some(answer) = current.then(|| lock(&SCREEN_ANSWER).take()).flatten() {
                let _ = answer.send(grant);
            }
            Ok(Value::Null)
        }
        // A pessoa parou de mostrar a tela.
        #[cfg(unix)]
        "screen-stop" => {
            if let Some((_, cancel)) = lock(&SHOWING).as_ref() {
                cancel.cancel();
            }
            Ok(Value::Null)
        }
        "cancel" => {
            if let Some(cancel) = lock(&TRANSFERS).get(get("id")?) {
                cancel.cancel();
            }
            Ok(Value::Null)
        }
        "mine" => {
            let mine = request["mine"] == true;
            node.peers().update(get("peer")?, |p| p.mine = mine).map(Value::from)
        }
        "forget" => node.forget(get("peer")?).map(Value::from),
        _ => Err(bad("op conhecido")),
    }
}

fn to_c(value: &Value) -> *mut c_char {
    // O JSON escapa o byte zero, então a conversão não falha.
    CString::new(value.to_string()).unwrap_or_default().into_raw()
}

/// Atende um pedido em JSON. O texto devolvido é liberado com [`kl_free`].
///
/// # Safety
/// `request` deve ser um texto C válido.
#[no_mangle]
pub unsafe extern "C" fn kl_call(request: *const c_char) -> *mut c_char {
    let answer = std::panic::catch_unwind(|| {
        // SAFETY: garantido por quem chama.
        let text = unsafe { CStr::from_ptr(request) };
        let request: Value = serde_json::from_slice(text.to_bytes()).map_err(|_| bad("JSON válido"))?;
        run(&request)
    });
    to_c(&match answer {
        Ok(Ok(value)) => json!({ "ok": value }),
        Ok(Err(e)) => json!({ "error": code(&e), "detail": e.to_string() }),
        Err(_) => json!({ "error": "internal", "detail": "falha interna" }),
    })
}

/// Passa a receber os avisos; devolve o número a usar em [`kl_next_event`].
#[no_mangle]
pub extern "C" fn kl_listen() -> u32 {
    EVENTS.listen()
}

/// Espera o próximo aviso por até `timeout_ms`; nulo se não houver. Depois de
/// outro [`kl_listen`], devolve `{"e":"stop"}`: parar de chamar.
/// O texto devolvido é liberado com [`kl_free`].
#[no_mangle]
pub extern "C" fn kl_next_event(listener: u32, timeout_ms: u32) -> *mut c_char {
    match EVENTS.next(listener, Duration::from_millis(timeout_ms.into())) {
        Some(event) => to_c(&event),
        None => std::ptr::null_mut(),
    }
}

/// `org.kalangos.kalango_link.Core.leave()`: ver [`leave`].
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_org_kalangos_kalango_1link_Core_leave(_env: *mut std::ffi::c_void, _class: *mut std::ffi::c_void) {
    let _ = std::panic::catch_unwind(leave);
}

/// Libera um texto devolvido por esta biblioteca.
///
/// # Safety
/// `text` deve ter vindo de [`kl_call`] ou [`kl_next_event`], uma vez só.
#[no_mangle]
pub unsafe extern "C" fn kl_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: criado por `CString::into_raw` em `to_c`.
        drop(unsafe { CString::from_raw(text) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tela_nova_assume_os_avisos() {
        let events: &'static Events = Box::leak(Box::new(Events::new()));
        let old = events.listen();
        let waiting = std::thread::spawn(move || events.next(old, Duration::from_secs(20)));
        std::thread::sleep(Duration::from_millis(50));
        let new = events.listen();
        // A escuta antiga acorda na hora e para, sem levar o aviso.
        assert_eq!(waiting.join().unwrap(), Some(json!({ "e": "stop" })));
        events.push(json!({ "e": "code" }));
        assert_eq!(events.next(old, Duration::ZERO), Some(json!({ "e": "stop" })));
        assert_eq!(events.next(new, Duration::ZERO), Some(json!({ "e": "code" })));
        assert_eq!(events.next(new, Duration::ZERO), None);
    }
}
