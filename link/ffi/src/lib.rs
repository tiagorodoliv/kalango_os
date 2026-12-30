//! A `kalango-link` para os apps, por três funções C.
//!
//! - [`kl_call`]: um pedido em JSON (`{"op": ...}`) e a resposta. Pode demorar
//!   (rede, pessoa): chamar fora da thread da interface;
//! - [`kl_next_event`]: espera o próximo aviso (`{"e": ...}`), numa thread só;
//! - [`kl_free`]: libera os textos devolvidos.
//!
//! A resposta é `{"ok": valor}` ou `{"error": código, "detail": texto}`; os
//! códigos estão em [`code`]. O estado é um por processo.

use std::collections::HashMap;
use std::ffi::{c_char, CStr, CString};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use kalango_link::channel::PERSON_TIMEOUT;
use kalango_link::invite::Invite;
use kalango_link::message::{DeviceKind, Platform, Reason, Text};
use kalango_link::names;
use kalango_link::node::{Handler, Node};
use kalango_link::peers::Peer;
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
static EVENTS: LazyLock<(Sender<Value>, Mutex<Receiver<Value>>)> = LazyLock::new(|| {
    let (tx, rx) = channel();
    (tx, Mutex::new(rx))
});
/// Perguntas na tela esperando a resposta da pessoa.
static QUESTIONS: LazyLock<Mutex<HashMap<String, Sender<bool>>>> = LazyLock::new(Mutex::default);
/// Envios e recebimentos que podem ser cancelados.
static TRANSFERS: LazyLock<Mutex<HashMap<String, CancelToken>>> = LazyLock::new(Mutex::default);

fn emit(event: Value) {
    let _ = EVENTS.0.send(event);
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

struct Events;

impl Handler for Events {
    /// O app não abre a janela de parear: só ele liga. Fica recusado por garantia.
    fn confirm_pairing(&self, _: &str, _: &str) -> bool {
        false
    }
    fn connected(&self, session: &Session) {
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
        if APP.get().is_none() {
            let platform = serde_json::from_value(request["platform"].clone()).unwrap_or(Platform::Unknown);
            let node = Node::open(&PathBuf::from(get("dir")?), get("name")?, DeviceKind::Phone, platform)?;
            // Corrida entre duas aberturas: fica a primeira.
            let _ = APP.set(App { node, downloads: get("downloads")?.into() });
        }
        return Ok(Value::Null);
    }
    let node = &APP.get().ok_or_else(|| bad("open"))?.node;
    let session = || node.session(get("peer")?).ok_or(Error::Closed);
    match op {
        "peers" => Ok(node
            .peers()
            .list()?
            .iter()
            .map(|p| {
                let mut v = peer_json(p);
                v["connected"] = node.session(&p.id()).is_some().into();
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
                node.connect(get("address")?, peer, &(Arc::new(Events) as Arc<dyn Handler>))?;
            }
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

/// Espera o próximo aviso por até `timeout_ms`; nulo se não houver.
/// O texto devolvido é liberado com [`kl_free`].
#[no_mangle]
pub extern "C" fn kl_next_event(timeout_ms: u32) -> *mut c_char {
    match lock(&EVENTS.1).recv_timeout(Duration::from_millis(timeout_ms.into())) {
        Ok(event) => to_c(&event),
        Err(_) => std::ptr::null_mut(),
    }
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
