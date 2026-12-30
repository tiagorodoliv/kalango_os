//! Janela com a tela de um celular ou computador (`kalango-shell --tela=ID`).
//!
//! O serviço dos dispositivos entrega o H.264 pelo socket dele
//! ([`crate::shell::devices`]); o `ffmpeg` o decodifica num processo à parte e
//! as imagens vão para a janela (`ui/screens/remote_screen.slint`). Mouse e
//! teclado voltam pelo mesmo socket.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kalango_link::screen::{self, Control, Input, Phase};
use serde_json::{json, Value};
use slint::platform::Key;
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer, Weak};

use crate::common::i18n::{self, tr};
use crate::shell::{devices, osd, outputs, session};
use crate::{Mode, RemoteScreenWindow};

/// Argumento do processo, seguido do identificador do aparelho.
pub const VIEW_ARG: &str = "--tela=";

/// Vai depois de cada imagem: sem o começo da próxima, o decodificador
/// esperaria por ela para saber que a atual terminou.
const END_OF_IMAGE: [u8; 6] = [0, 0, 0, 1, 9, 0xF0];
/// Menor intervalo entre dois movimentos do mouse enviados.
const MOVE_GAP: Duration = Duration::from_millis(12);

/// Abre a janela do aparelho (botão nas Configurações).
pub fn open(device: &str) {
    let _ = Command::new(session::own_exe())
        .arg(format!("{VIEW_ARG}{device}"))
        .stdin(Stdio::null())
        .spawn()
        .map(|mut child| std::thread::spawn(move || child.wait()));
}

/// Cada pedido (o primeiro e os "Tentar de novo"); avisos dos antigos não valem.
static ATTEMPT: AtomicU32 = AtomicU32::new(0);

/// Última imagem decodificada, esperando a janela desenhar.
type Latest = Arc<Mutex<Option<SharedPixelBuffer<Rgba8Pixel>>>>;

/// Roda a janela até ela ser fechada.
pub fn run(device: &str) -> Result<(), slint::PlatformError> {
    crate::select_renderer(Mode::Settings);
    let ui = RemoteScreenWindow::new()?;
    slint::set_xdg_app_id("kalango-tela")?;
    i18n::apply();
    let (accent, light) = osd::colors();
    ui.set_accent(accent);
    ui.set_light(light);

    let link: Rc<RefCell<Option<UnixStream>>> = Rc::default();
    connect(&ui, device, &link);
    let (weak, again, device) = (ui.as_weak(), link.clone(), device.to_string());
    ui.on_retry(move || {
        if let Some(ui) = weak.upgrade() {
            connect(&ui, &device, &again);
        }
    });

    let sender = link.clone();
    let send = Rc::new(move |input: Input| {
        if let Some(link) = sender.borrow().as_ref() {
            let _ = screen::write_control(link, &Control::Input(input));
        }
    });
    let (out, last) = (send.clone(), Cell::new(Instant::now()));
    ui.on_touched(move |phase, x, y| {
        let phase = match phase {
            0 => Phase::Down,
            1 if last.get().elapsed() < MOVE_GAP => return,
            1 => Phase::Move,
            _ => Phase::Up,
        };
        last.set(Instant::now());
        out(Input::Touch { phase, x, y });
    });
    let (out, weak) = (send.clone(), ui.as_weak());
    ui.on_secondary(move |x, y| {
        // No celular o botão direito é "voltar", como nos programas do gênero.
        out(if weak.upgrade().is_some_and(|ui| ui.get_phone()) {
            Input::Key { key: "back".into() }
        } else {
            Input::Secondary { x, y }
        });
    });
    let out = send.clone();
    // O Slint conta o quanto o conteúdo anda; aqui, para onde se rola.
    ui.on_scrolled(move |x, y, dx, dy| out(Input::Scroll { x, y, dx: -dx, dy: -dy }));
    let out = send.clone();
    ui.on_navigate(move |key| out(Input::Key { key: key.into() }));
    let out = send;
    ui.on_key(move |text, ctrl| {
        if let Some(input) = typed(&text, ctrl) {
            out(input);
        }
    });
    ui.run()
}

/// O que uma tecla vira do outro lado.
fn typed(text: &str, ctrl: bool) -> Option<Input> {
    let c = text.chars().next()?;
    if ctrl {
        // Ctrl+V: o que foi copiado neste computador é escrito lá.
        let paste = matches!(c, 'v' | 'V' | '\u{16}');
        return paste.then(clipboard).flatten().map(|text| Input::Text { text });
    }
    let keys = [
        (Key::Return, "enter"),
        (Key::Tab, "tab"),
        (Key::Backspace, "backspace"),
        (Key::Delete, "delete"),
        (Key::Escape, "escape"),
        (Key::UpArrow, "up"),
        (Key::DownArrow, "down"),
        (Key::LeftArrow, "left"),
        (Key::RightArrow, "right"),
        (Key::Home, "line-start"),
        (Key::End, "line-end"),
        (Key::PageUp, "page-up"),
        (Key::PageDown, "page-down"),
    ];
    if let Some((_, name)) = keys.iter().find(|(key, _)| char::from(*key) == c) {
        return Some(Input::Key { key: (*name).into() });
    }
    // Shift, Alt, F1... também chegam como texto.
    let special = c.is_control() || ('\u{E000}'..='\u{F8FF}').contains(&c);
    (!special).then(|| Input::Text { text: text.into() })
}

fn clipboard() -> Option<String> {
    let out = Command::new("wl-paste").args(["-n", "-t", "text"]).stdin(Stdio::null()).output().ok()?;
    // O limite de um texto em `kalango_link::screen`.
    let mut text = String::from_utf8(out.stdout).ok()?;
    if text.len() > 4096 {
        let end = (0..=4096).rev().find(|i| text.is_char_boundary(*i))?;
        text.truncate(end);
    }
    (!text.is_empty()).then_some(text)
}

/// Pede a tela ao serviço; os avisos chegam à janela por outra thread.
fn connect(ui: &RemoteScreenWindow, device: &str, link: &Rc<RefCell<Option<UnixStream>>>) {
    let attempt = ATTEMPT.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_live(false);
    ui.set_ended(false);
    ui.set_message(tr("Connecting...", "Conectando...").into());
    let stream = devices::open_screen(device);
    *link.borrow_mut() = stream.as_ref().and_then(|s| s.try_clone().ok());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let why = stream.map_or("off".into(), |s| receive(&s, &weak, attempt));
        update(&weak, attempt, move |ui| {
            if why == "open" {
                // Já há uma janela deste aparelho: ela vem para a frente.
                session::raise_app("kalango-tela");
                let _ = slint::quit_event_loop();
                return;
            }
            ui.set_live(false);
            ui.set_ended(true);
            ui.set_message(reason(&why, ui.get_phone()).into());
        });
    });
}

fn update(ui: &Weak<RemoteScreenWindow>, attempt: u32, change: impl FnOnce(&RemoteScreenWindow) + Send + 'static) {
    let _ = ui.upgrade_in_event_loop(move |ui| {
        if ATTEMPT.load(Ordering::SeqCst) == attempt {
            change(&ui);
        }
    });
}

fn reason(why: &str, phone: bool) -> &'static str {
    match why {
        "ended" => tr("The other side stopped showing the screen.", "O outro lado parou de mostrar a tela."),
        "declined" => tr("The request was declined.", "O pedido foi recusado."),
        "timeout" => tr("Nobody answered there.", "Ninguém respondeu lá."),
        "locked" => tr("It is locked. Unlock it and try again.", "Está bloqueado. Desbloqueie e tente de novo."),
        "busy" => tr("Its screen is already being shown.", "A tela dele já está sendo mostrada."),
        "not-mine" if phone => tr(
            "In KalangOS Link on the phone, open this computer and choose \"Mine\".",
            "No KalangOS Link do celular, abra este computador e escolha \"Meu\".",
        ),
        "not-mine" => tr(
            "On that computer, open Settings, Devices and choose \"Mine\" for this one.",
            "Naquele computador, abra Configurações, Dispositivos e escolha \"Meu\" para este.",
        ),
        "away" => tr("Out of reach. Open KalangOS Link on it.", "Fora de alcance. Abra o KalangOS Link nele."),
        "old" => tr("Update KalangOS Link there to see the screen.", "Atualize o KalangOS Link lá para ver a tela."),
        "off" => tr("Devices is not running.", "Os Dispositivos não estão ligados."),
        "decoder" => tr("The video could not be opened (ffmpeg).", "Não foi possível abrir o vídeo (ffmpeg)."),
        _ => tr("The connection was lost.", "A conexão caiu."),
    }
}

/// Recebe até o fim; devolve o motivo.
fn receive(stream: &UnixStream, ui: &Weak<RemoteScreenWindow>, attempt: u32) -> String {
    let mut decoder: Option<Decoder> = None;
    let mut why = "lost".to_string();
    while let Ok((kind, body)) = screen::read_packet(stream) {
        if kind != screen::CONTROL {
            if let Some(d) = &mut decoder {
                if d.write(&body).is_err() {
                    why = "decoder".into();
                    break;
                }
            }
            continue;
        }
        let Ok(message) = serde_json::from_slice::<Value>(&body) else { continue };
        match message["c"].as_str().unwrap_or_default() {
            "about" => {
                let name = message["name"].as_str().unwrap_or_default().to_string();
                let phone = message["phone"] == true;
                update(ui, attempt, move |ui| {
                    ui.set_device_name(name.as_str().into());
                    ui.set_phone(phone);
                    ui.set_message(
                        format!("{} {}.", tr("Accept the request on", "Aceite o pedido em"), name).into(),
                    );
                });
            }
            "start" => {
                let control = message["control"] == true;
                update(ui, attempt, move |ui| {
                    ui.set_control(control);
                    ui.set_message(tr("Starting...", "Iniciando...").into());
                });
            }
            "size" => {
                let side = |key: &str| message[key].as_u64().unwrap_or(0) as u32;
                // Fecha o anterior antes de abrir outro.
                drop(decoder.take());
                match Decoder::start(side("width"), side("height"), ui.clone(), attempt) {
                    Ok(new) => decoder = Some(new),
                    Err(e) => {
                        eprintln!("kalango-shell: ffmpeg: {e}");
                        why = "decoder".into();
                        break;
                    }
                }
            }
            "end" => {
                why = message["why"].as_str().unwrap_or_default().into();
                break;
            }
            _ => {}
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
    why
}

/// O `ffmpeg` decodificando um tamanho de imagem.
struct Decoder {
    child: Child,
    input: ChildStdin,
}

impl Decoder {
    fn start(width: u32, height: u32, ui: Weak<RemoteScreenWindow>, attempt: u32) -> std::io::Result<Self> {
        if !(16..=8192).contains(&width) || !(16..=8192).contains(&height) {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut child = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "quiet", "-nostdin", "-protocol_whitelist", "pipe"])
            // Medido: cerca de 5 ms por imagem. Sem `-fflags nobuffer`, que joga
            // fora a primeira imagem completa, e com uma thread na entrada e na
            // saída: cada uma a mais segura uma imagem.
            .args(["-probesize", "32", "-analyzeduration", "0", "-fpsprobesize", "0", "-flags", "low_delay"])
            .args(["-threads", "1", "-f", "h264", "-i", "pipe:0"])
            .args(["-threads", "1", "-fps_mode", "passthrough", "-s", &format!("{width}x{height}")])
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-flush_packets", "1", "pipe:1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        let mut output = child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        std::thread::spawn(move || {
            let latest = Latest::default();
            let mut first = true;
            loop {
                let mut image = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
                if output.read_exact(image.make_mut_bytes()).is_err() {
                    return;
                }
                // Janela atrasada: só a mais nova interessa.
                let waiting = latest.lock().is_ok_and(|mut l| l.replace(image).is_some());
                if !waiting {
                    let (latest, resize) = (latest.clone(), std::mem::take(&mut first));
                    update(&ui, attempt, move |ui| {
                        let image = latest.lock().ok().and_then(|mut l| l.take());
                        if let Some(image) = image {
                            ui.set_frame(slint::Image::from_rgba8(image));
                        }
                        if resize {
                            fit(ui, width, height);
                            ui.set_live(true);
                        }
                    });
                }
            }
        });
        Ok(Self { child, input })
    }

    fn write(&mut self, image: &[u8]) -> std::io::Result<()> {
        self.input.write_all(image)?;
        self.input.write_all(&END_OF_IMAGE)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Janela na proporção da tela mostrada, sem passar do monitor.
fn fit(ui: &RemoteScreenWindow, width: u32, height: u32) {
    if ui.window().is_maximized() || ui.window().is_fullscreen() {
        return;
    }
    let (w, h) = outputs::primary_size().unwrap_or((1366, 768));
    let (max_w, max_h) = (w as f32 * 0.8, h as f32 * 0.82 - 48.0);
    let (width, height) = (width as f32, height as f32);
    let scale = (max_w / width).min(max_h / height).min(1.0);
    let bar = if ui.get_phone() || !ui.get_control() { 48.0 } else { 0.0 };
    ui.window().set_size(slint::LogicalSize::new((width * scale).max(260.0), height * scale + bar));
}

/// O pedido feito ao serviço.
pub(crate) fn request_line(device: &str) -> String {
    format!("{}\n", json!({ "op": "screen", "device": device }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teclas_viram_nomes_e_modificadores_nao_viram_texto() {
        let key = |k: Key| typed(&char::from(k).to_string(), false);
        assert_eq!(key(Key::Return), Some(Input::Key { key: "enter".into() }));
        assert_eq!(key(Key::Escape), Some(Input::Key { key: "escape".into() }));
        assert_eq!(key(Key::Shift), None);
        assert_eq!(key(Key::F1), None);
        assert_eq!(typed("ç", false), Some(Input::Text { text: "ç".into() }));
        assert_eq!(typed("c", true), None);
    }
}
