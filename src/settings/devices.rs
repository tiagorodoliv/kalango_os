//! Página Configurações → Dispositivos: mostra o estado do serviço
//! ([`crate::shell::devices`]) e manda os pedidos da pessoa a ele.
//!
//! Com a página na tela o estado é pedido a cada segundo, numa thread. É esse
//! pedido que mantém o computador aceitando aparelhos novos: saindo da
//! página, o serviço deixa de aceitar sozinho.

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel, Weak};

use crate::common::i18n::tr;
use crate::shell::{devices as service, session};
use crate::{AppWindow, DeviceEntry, DeviceJob, DeviceMessage, Devices, Mode};

/// Número da página em `ui/screens/settings.slint`.
const PAGE: i32 = 16;

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(items)))
}

fn text(v: &Value) -> slint::SharedString {
    v.as_str().unwrap_or_default().into()
}

fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn entry(d: &Value) -> DeviceEntry {
    let jobs = array(&d["jobs"])
        .iter()
        .map(|j| {
            let (done, total) = (j["done"].as_f64().unwrap_or(0.0), j["total"].as_f64().unwrap_or(0.0));
            DeviceJob {
                number: j["job"].as_i64().unwrap_or(0) as i32,
                name: text(&j["name"]),
                progress: if total > 0.0 { (done / total) as f32 } else { -1.0 },
            }
        })
        .collect();
    DeviceEntry {
        id: text(&d["id"]),
        name: text(&d["name"]),
        phone: d["phone"] == true,
        mine: d["mine"] == true,
        connected: d["connected"] == true,
        screen: d["screen"] == true,
        jobs: model(jobs),
    }
}

fn message(m: &Value) -> DeviceMessage {
    use chrono::TimeZone;
    let time = m["time"].as_i64().and_then(|t| chrono::Local.timestamp_opt(t, 0).single());
    DeviceMessage {
        text: text(&m["body"]),
        time: time.map(|t| t.format("%H:%M").to_string()).unwrap_or_default().into(),
        outgoing: m["out"] == true,
    }
}

/// Põe o estado do serviço na tela.
fn show(d: &Devices, state: &Value) {
    let list = array(&state["devices"]);
    d.set_list(model(list.iter().map(entry).collect()));
    d.set_pairing(state["pairing"] == true);
    let code = state["question"]["code"].as_str().unwrap_or_default();
    // "482193" → "482 193".
    d.set_code(if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]).into() } else { code.into() });
    d.set_code_name(text(&state["question"]["name"]));
    let just = state["justPaired"].as_str().unwrap_or_default();
    let name_of = |id: &str| list.iter().find(|p| p["id"] == id).map(|p| text(&p["name"])).unwrap_or_default();
    if !just.is_empty() {
        d.set_adding(false);
    }
    d.set_just_paired(just.into());
    d.set_just_paired_name(name_of(just));

    let current = d.get_current();
    if let Some(open) = list.iter().find(|p| p["id"] == current.as_str()) {
        d.set_device(entry(open));
        d.set_messages(model(array(&open["messages"]).iter().map(message).collect()));
    } else if !current.is_empty() {
        // Esquecido pelo outro lado.
        d.set_current("".into());
    }
}

/// Liga a página ao serviço (Configurações da sessão real). O timer devolvido
/// pede o estado enquanto a página está na tela.
pub fn install(ui: &AppWindow, mode: Mode) -> Option<Timer> {
    if !(session::is_native() && mode == Mode::Settings) {
        return None;
    }
    let d = ui.global::<Devices>();
    d.set_available(true);
    d.set_enabled(service::enabled());
    d.set_computer_name(service::computer_name().into());

    // Um pedido de cada vez: com o serviço lento, os seguintes esperam.
    let asking = Arc::new(AtomicBool::new(false));
    let weak = ui.as_weak();
    let ask = Rc::new(move || {
        let Some(ui) = weak.upgrade() else { return };
        let d = ui.global::<Devices>();
        let on_screen = ui.get_settings_page() == PAGE && !ui.window().is_minimized();
        if !on_screen || !d.get_enabled() || asking.swap(true, Ordering::SeqCst) {
            return;
        }
        let pairing = d.get_adding() || (slint::Model::row_count(&d.get_list()) == 0 && d.get_just_paired().is_empty());
        let (weak, asking) = (weak.clone(), asking.clone());
        std::thread::spawn(move || {
            let state = if service::ensure_service() {
                service::request(&json!({ "op": "state", "pairing": pairing }))
            } else {
                None
            };
            let _ = weak.upgrade_in_event_loop(move |ui| {
                asking.store(false, Ordering::SeqCst);
                let d = ui.global::<Devices>();
                d.set_failed(state.is_none());
                d.set_blocked(service::port_blocked());
                if let Some(state) = state {
                    // Redesenhar igual tiraria o foco e a rolagem à toa.
                    let key = format!("{state}{}", d.get_current());
                    thread_local!(static LAST: RefCell<String> = RefCell::default());
                    LAST.with_borrow_mut(|last| {
                        if *last != key {
                            show(&d, &state);
                            *last = key;
                        }
                    });
                }
            });
        });
    });

    let refresh = ask.clone();
    d.on_refresh(move || refresh());

    let weak = ui.as_weak();
    d.on_set_enabled(move |on| {
        if let Err(err) = service::set_enabled(on) {
            eprintln!("kalango-shell: dispositivos.conf: {err}");
        }
        if !on {
            std::thread::spawn(|| service::open_firewall(false));
        }
        if let Some(ui) = weak.upgrade() {
            let d = ui.global::<Devices>();
            d.set_current("".into());
            d.set_adding(false);
        }
    });
    let act = |ui: Weak<AppWindow>, body: Value| {
        std::thread::spawn(move || {
            service::request(&body);
            let _ = ui.upgrade_in_event_loop(|ui| ui.global::<Devices>().invoke_refresh());
        });
    };
    let weak = ui.as_weak();
    d.on_answer_code(move |yes| {
        if let Some(ui) = weak.upgrade() {
            ui.global::<Devices>().set_code("".into());
        }
        act(weak.clone(), json!({ "op": "answer", "yes": yes }));
    });
    let weak = ui.as_weak();
    d.on_set_mine(move |id, mine| act(weak.clone(), json!({ "op": "mine", "device": id.as_str(), "mine": mine })));
    let weak = ui.as_weak();
    d.on_forget(move |id| act(weak.clone(), json!({ "op": "forget", "device": id.as_str() })));
    let weak = ui.as_weak();
    d.on_send_text(move |id, body| act(weak.clone(), json!({ "op": "text", "device": id.as_str(), "body": body.as_str() })));
    let weak = ui.as_weak();
    d.on_cancel(move |id, job| act(weak.clone(), json!({ "op": "cancel", "device": id.as_str(), "job": job })));
    d.on_show_screen(|id| crate::shell::screen_view::open(&id));
    d.on_send_files(|id| {
        std::thread::spawn(move || {
            let paths = pick();
            if !paths.is_empty() {
                service::request(&json!({ "op": "send", "device": id.as_str(), "paths": paths }));
            }
        });
    });

    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), move || ask());
    Some(timer)
}

/// Seletor de arquivos.
fn pick() -> Vec<PathBuf> {
    let out = Command::new("zenity")
        .args(["--file-selection", "--multiple", "--separator=\n", "--title", tr("Send files", "Enviar arquivos")])
        .output();
    let Ok(out) = out else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout).lines().filter(|l| l.starts_with('/')).map(PathBuf::from).collect()
}
