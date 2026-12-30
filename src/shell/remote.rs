//! Esta tela vista (e controlada) por outro aparelho: captura, mouse e teclado.
//!
//! O serviço dos dispositivos ([`crate::shell::devices`]) pergunta à pessoa e
//! só então chama [`start`], que devolve a ponta local da
//! [`kalango_link::screen`]. A captura é do `wf-recorder` (H.264 pela saída
//! padrão); os toques viram um mouse virtual e o texto, um teclado virtual do
//! próprio labwc. Tudo termina quando a outra ponta fecha.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kalango_link::screen::{self, Control, Input, Phase};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

use crate::settings::displays;
use crate::shell::session;

/// Maior lado do vídeo.
const MAX_SIDE: u32 = 1920;
/// Fim de imagem se nada mais chega neste tempo (a próxima vem em ~33 ms).
const UNIT_GAP: Duration = Duration::from_millis(8);
/// Começo de cada imagem: o "access unit delimiter" do H.264.
const AUD: [u8; 5] = [0, 0, 0, 1, 9];

// Códigos do botão no Linux (input-event-codes.h).
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// A tela está bloqueada (ou em demonstração: `gtklock`/`swaylock` rodando).
pub fn locked() -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(me) = std::fs::metadata("/proc/self").map(|m| m.uid()) else { return true };
    let Ok(processes) = std::fs::read_dir("/proc") else { return true };
    processes.flatten().any(|p| {
        std::fs::read_to_string(p.path().join("comm")).is_ok_and(|c| matches!(c.trim(), "gtklock" | "swaylock"))
            && p.metadata().is_ok_and(|m| m.uid() == me)
    })
}

/// O monitor mostrado.
#[derive(Clone, Debug, PartialEq)]
struct Monitor {
    name: String,
    /// Tamanho do vídeo.
    size: (u32, u32),
}

/// Tamanho do vídeo de uma tela: cabe em [`MAX_SIDE`], com lados pares.
fn video_size(width: u32, height: u32) -> (u32, u32) {
    let scale = (f64::from(MAX_SIDE) / f64::from(width.max(height).max(1))).min(1.0);
    let even = |v: u32| ((f64::from(v) * scale / 2.0).round() as u32 * 2).max(16);
    (even(width), even(height))
}

fn monitor() -> Option<Monitor> {
    let out = Command::new("wlr-randr").stdin(Stdio::null()).output().ok()?;
    let outputs = displays::parse(&String::from_utf8_lossy(&out.stdout));
    let config = displays::config_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let output = displays::primary(&outputs, &config)?;
    let mode = output.modes.iter().find(|m| m.current)?;
    let (w, h) = if output.transform.ends_with("90") || output.transform.ends_with("270") {
        (mode.height, mode.width)
    } else {
        (mode.width, mode.height)
    };
    Some(Monitor { name: output.name.clone(), size: video_size(w, h) })
}

/// Começa a mostrar o monitor principal; com `control`, obedece aos toques e
/// teclas. Termina quando a ponta devolvida fechar.
pub fn start(control: bool) -> std::io::Result<UnixStream> {
    let other = |what: &str| std::io::Error::other(what.to_string());
    let monitor = monitor().ok_or_else(|| other("nenhum monitor"))?;
    let hands = if control { Some(Hands::new(&monitor.name).map_err(|e| other(&e))?) } else { None };
    let (local, ours) = UnixStream::pair()?;
    let child = record(&monitor)?;
    let ended = Arc::new(AtomicBool::new(false));
    let (video, done) = (ours.try_clone()?, ended.clone());
    std::thread::Builder::new().name("tela-video".into()).spawn(move || {
        show(monitor, child, &video, &done);
        let _ = video.shutdown(std::net::Shutdown::Both);
    })?;
    std::thread::Builder::new().name("tela-toques".into()).spawn(move || {
        obey(&ours, hands);
        ended.store(true, Ordering::SeqCst);
        let _ = ours.shutdown(std::net::Shutdown::Both);
    })?;
    Ok(local)
}

// -------------------------------------------------------------- captura

fn record(monitor: &Monitor) -> std::io::Result<Child> {
    let (w, h) = monitor.size;
    // Se o serviço cair, o gravador cai junto: sozinho ele seguiria capturando.
    Command::new("setpriv")
        .args(["--pdeathsig", "KILL", "wf-recorder"])
        // Sem esperar mudança na tela: imagens constantes, e a completa de
        // cada segundo chega mesmo com tudo parado.
        .args(["-y", "-D", "-r", "30", "-o", &monitor.name])
        .args(["-c", "libx264", "-x", "yuv420p", "-m", "h264", "-f", "pipe:1"])
        // Cores na faixa e na matriz de vídeo comum (16-235, BT.709): na faixa
        // inteira o decodificador do celular escurece os tons.
        .args(["-F", &format!("scale={w}:{h}:in_range=pc:out_range=tv:out_color_matrix=bt709")])
        .args(["-p", "preset=ultrafast", "-p", "tune=zerolatency", "-p", "crf=26"])
        .args(["-p", "x264-params=aud=1:keyint=30:scenecut=0:threads=4:vbv-maxrate=8000:vbv-bufsize=2000:fullrange=off:colormatrix=bt709:colorprim=bt709:transfer=bt709"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

/// Manda o vídeo até a outra ponta fechar. O `wf-recorder` sai quando o monitor
/// muda (resolução, cabo): recomeça com o novo tamanho.
fn show(mut monitor: Monitor, mut child: Child, local: &UnixStream, ended: &AtomicBool) {
    loop {
        let begun = Instant::now();
        let (width, height) = monitor.size;
        let sent = screen::write_control(local, &Control::Size { width, height })
            .and_then(|()| child.stdout.take().map_or(Ok(()), |out| send_video(out, local, ended)));
        let _ = child.kill();
        let _ = child.wait();
        if sent.is_err() || ended.load(Ordering::SeqCst) || begun.elapsed() < Duration::from_secs(2) {
            return;
        }
        std::thread::sleep(Duration::from_millis(700));
        let Some(now) = self::monitor() else { return };
        monitor = now;
        match record(&monitor) {
            Ok(new) => child = new,
            Err(_) => return,
        }
    }
}

/// `Ok` quando o gravador saiu; erro quando a outra ponta fechou.
fn send_video(mut out: std::process::ChildStdout, local: &UnixStream, ended: &AtomicBool) -> std::io::Result<()> {
    let mut units = Units::default();
    let mut chunk = vec![0; 256 * 1024];
    loop {
        if ended.load(Ordering::SeqCst) {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        let wait = if units.pending() { UNIT_GAP } else { Duration::from_millis(500) };
        let wait = Timespec { tv_sec: 0, tv_nsec: wait.as_nanos() as i64 };
        let ready = poll(&mut [PollFd::new(&out, PollFlags::IN)], Some(&wait))?;
        let images = if ready == 0 {
            units.flush().into_iter().collect()
        } else {
            match out.read(&mut chunk)? {
                0 => return Ok(()),
                n => units.push(&chunk[..n]),
            }
        };
        for image in images {
            let kind = if is_key(&image) { screen::VIDEO_KEY } else { screen::VIDEO };
            screen::write_packet(local, kind, &image)?;
        }
    }
}

/// Separa o H.264 em imagens. O fim de uma só se conhece pelo começo da
/// seguinte; esperar por ele atrasaria tudo em um quadro, por isso o silêncio
/// na saída também encerra ([`Units::flush`]).
#[derive(Default)]
struct Units {
    buffer: Vec<u8>,
}

impl Units {
    fn pending(&self) -> bool {
        self.buffer.starts_with(&AUD)
    }

    fn push(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        // O marcador pode ter chegado partido em dois.
        let mut from = self.buffer.len().saturating_sub(AUD.len() - 1);
        self.buffer.extend_from_slice(data);
        let mut images = Vec::new();
        while let Some(at) = find(&self.buffer, from) {
            let rest = self.buffer.split_off(at);
            let image = std::mem::replace(&mut self.buffer, rest);
            // O que vem antes do primeiro marcador (avisos do gravador, resto
            // de uma imagem cortada pelo `flush`) não é uma imagem.
            if image.starts_with(&AUD) {
                images.push(image);
            }
            from = AUD.len();
        }
        images
    }

    fn flush(&mut self) -> Option<Vec<u8>> {
        self.pending().then(|| std::mem::take(&mut self.buffer))
    }
}

fn find(data: &[u8], from: usize) -> Option<usize> {
    data.get(from..)?.windows(AUD.len()).position(|w| w == AUD).map(|i| from + i)
}

/// A imagem não depende das anteriores (tem uma fatia IDR).
fn is_key(image: &[u8]) -> bool {
    image.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 31 == 5)
}

// -------------------------------------------------------- mouse e teclado

fn obey(local: &UnixStream, mut hands: Option<Hands>) {
    while let Ok((kind, body)) = screen::read_packet(local) {
        if kind != screen::CONTROL {
            continue;
        }
        // `NeedKey`: vem uma imagem completa por segundo, não há o que pedir.
        if let (Ok(Control::Input(input)), Some(h)) = (serde_json::from_slice(&body), hands.as_mut()) {
            if let Err(e) = h.apply(&input) {
                eprintln!("kalango-shell: tela remota: {e}");
                return;
            }
        }
    }
}

struct Wl;

macro_rules! ignore {
    ($($proxy:ty),*) => {$(
        impl Dispatch<$proxy, ()> for Wl {
            fn event(_: &mut Self, _: &$proxy, _: <$proxy as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore!(
    ZwlrVirtualPointerManagerV1,
    ZwlrVirtualPointerV1,
    ZwpVirtualKeyboardManagerV1,
    ZwpVirtualKeyboardV1,
    wl_seat::WlSeat
);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Wl {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

/// Nome de cada monitor, preenchido pelos eventos.
impl Dispatch<wl_output::WlOutput, std::sync::Mutex<String>> for Wl {
    fn event(_: &mut Self, _: &wl_output::WlOutput, event: wl_output::Event, name: &std::sync::Mutex<String>, _: &Connection, _: &QueueHandle<Self>) {
        if let (wl_output::Event::Name { name: new }, Ok(mut name)) = (event, name.lock()) {
            *name = new;
        }
    }
}

/// O mouse e o teclado virtuais de quem controla.
struct Hands {
    queue: EventQueue<Wl>,
    pointer: ZwlrVirtualPointerV1,
    keyboard: ZwpVirtualKeyboardV1,
    keys: Keymap,
    begun: Instant,
    pressed: bool,
}

/// Escala das posições (o protocolo usa inteiros).
const EXTENT: u32 = 1 << 16;

impl Hands {
    fn new(monitor: &str) -> Result<Self, String> {
        let text = |e: &dyn std::fmt::Display| format!("mouse e teclado: {e}");
        let conn = Connection::connect_to_env().map_err(|e| text(&e))?;
        let (globals, mut queue) = registry_queue_init::<Wl>(&conn).map_err(|e| text(&e))?;
        let qh = queue.handle();
        let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ()).map_err(|e| text(&e))?;
        let pointers: ZwlrVirtualPointerManagerV1 = globals.bind(&qh, 2..=2, ()).map_err(|e| text(&e))?;
        let keyboards: ZwpVirtualKeyboardManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|e| text(&e))?;
        // O nome dos monitores chega a partir da versão 4.
        let outputs: Vec<wl_output::WlOutput> = globals
            .contents()
            .clone_list()
            .iter()
            .filter(|g| g.interface == "wl_output" && g.version >= 4)
            .map(|g| globals.registry().bind(g.name, 4, &qh, std::sync::Mutex::new(String::new())))
            .collect();
        queue.roundtrip(&mut Wl).map_err(|e| text(&e))?;
        let output = outputs.iter().find(|o| {
            use wayland_client::Proxy;
            o.data::<std::sync::Mutex<String>>().and_then(|n| n.lock().ok().map(|n| *n == monitor)).unwrap_or(false)
        });
        let pointer = pointers.create_virtual_pointer_with_output(Some(&seat), output, &qh, ());
        let keyboard = keyboards.create_virtual_keyboard(&seat, &qh, ());
        let mut hands = Self { queue, pointer, keyboard, keys: Keymap::new(), begun: Instant::now(), pressed: false };
        hands.upload_keymap()?;
        hands.sync()?;
        Ok(hands)
    }

    fn now(&self) -> u32 {
        self.begun.elapsed().as_millis() as u32
    }

    /// Manda ao labwc e confere se a conexão vive.
    fn sync(&mut self) -> Result<(), String> {
        self.queue.roundtrip(&mut Wl).map(drop).map_err(|e| format!("mouse e teclado: {e}"))
    }

    fn move_to(&self, x: f32, y: f32) {
        let at = |v: f32| (v.clamp(0.0, 1.0) * (EXTENT - 1) as f32) as u32;
        self.pointer.motion_absolute(self.now(), at(x), at(y), EXTENT, EXTENT);
        self.pointer.frame();
    }

    fn button(&self, button: u32, down: bool) {
        let state = if down { wl_pointer::ButtonState::Pressed } else { wl_pointer::ButtonState::Released };
        self.pointer.button(self.now(), button, state);
        self.pointer.frame();
    }

    fn apply(&mut self, input: &Input) -> Result<(), String> {
        match input {
            Input::Touch { phase, x, y } => {
                self.move_to(*x, *y);
                let down = match phase {
                    Phase::Down => true,
                    Phase::Move => self.pressed,
                    Phase::Up => false,
                };
                if down != self.pressed {
                    self.pressed = down;
                    self.button(BTN_LEFT, down);
                }
            }
            Input::Secondary { x, y } => {
                self.move_to(*x, *y);
                self.button(BTN_RIGHT, true);
                self.button(BTN_RIGHT, false);
            }
            Input::Scroll { x, y, dx, dy } => {
                self.move_to(*x, *y);
                // Um movimento da altura toda rola cerca de uma página.
                for (axis, value) in [(wl_pointer::Axis::VerticalScroll, dy), (wl_pointer::Axis::HorizontalScroll, dx)] {
                    if *value != 0.0 {
                        // Sem `axis_source`: vale a origem padrão, a mesma da rodinha.
                        // Duas origens entre um quadro e outro derrubam o wlroots
                        // 0.18 (`cached_axis_source == source`), e a sessão junto.
                        self.pointer.axis(self.now(), axis, f64::from(*value) * 800.0);
                    }
                }
                self.pointer.frame();
            }
            Input::Text { text } => {
                for c in text.chars() {
                    match c {
                        '\n' | '\r' => self.tap(RETURN)?,
                        '\t' => self.tap(TAB)?,
                        c if c.is_control() => {}
                        c => self.tap(&keysym(c))?,
                    }
                }
            }
            Input::Key { key } => match key.as_str() {
                "menu" => {
                    session::open("launcher");
                }
                name => {
                    if let Some((_, sym)) = KEYS.iter().find(|(k, _)| *k == name) {
                        self.tap(sym)?;
                    }
                }
            },
            Input::Unknown => {}
        }
        self.sync()
    }

    /// Aperta e solta a tecla que escreve `sym`.
    fn tap(&mut self, sym: &str) -> Result<(), String> {
        let (code, new) = self.keys.code(sym);
        if new {
            self.upload_keymap()?;
        }
        self.keyboard.key(self.now(), code, wl_keyboard::KeyState::Pressed.into());
        self.keyboard.key(self.now(), code, wl_keyboard::KeyState::Released.into());
        // Colar um texto longo de uma vez estouraria a fila do labwc.
        self.sync()
    }

    fn upload_keymap(&mut self) -> Result<(), String> {
        let send = || -> std::io::Result<()> {
            let mut file = anonymous_file()?;
            let text = self.keys.xkb();
            file.write_all(text.as_bytes())?;
            file.write_all(&[0])?;
            file.seek(SeekFrom::Start(0))?;
            self.keyboard.keymap(wl_keyboard::KeymapFormat::XkbV1.into(), file.as_fd(), text.len() as u32 + 1);
            Ok(())
        };
        send().map_err(|e| format!("teclado: {e}"))?;
        self.sync()
    }
}

impl Drop for Hands {
    fn drop(&mut self) {
        if self.pressed {
            self.button(BTN_LEFT, false);
        }
        self.pointer.destroy();
        self.keyboard.destroy();
        let _ = self.sync();
    }
}

/// Arquivo sem nome no disco (a pasta é só da pessoa).
fn anonymous_file() -> std::io::Result<std::fs::File> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or(std::io::ErrorKind::NotFound)?;
    let path = std::path::Path::new(&dir).join(format!("kalango-teclado-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path)?;
    std::fs::remove_file(&path)?;
    Ok(file)
}

const RETURN: &str = "Return";
const TAB: &str = "Tab";

/// Nomes de `Input::Key` que um computador entende (`docs/dispositivos.md`).
const KEYS: &[(&str, &str)] = &[
    ("enter", RETURN),
    ("tab", TAB),
    ("backspace", "BackSpace"),
    ("delete", "Delete"),
    ("escape", "Escape"),
    ("up", "Up"),
    ("down", "Down"),
    ("left", "Left"),
    ("right", "Right"),
    ("line-start", "Home"),
    ("line-end", "End"),
    ("page-up", "Prior"),
    ("page-down", "Next"),
];

/// Nome do xkb para uma letra.
fn keysym(c: char) -> String {
    format!("U{:04X}", u32::from(c))
}

/// Teclado com uma tecla por letra: escreve qualquer coisa sem depender do
/// teclado configurado no computador. Letra nova ganha uma tecla (e o labwc
/// recebe o mapa outra vez); com todas ocupadas, a mais antiga cede a vez.
struct Keymap {
    syms: Vec<String>,
    codes: HashMap<String, u32>,
    next: usize,
}

/// Teclas disponíveis: o X11 (Xwayland) só vai até a 255, e as 8 primeiras
/// não existem.
const MAX_KEYS: usize = 240;

impl Keymap {
    fn new() -> Self {
        let mut map = Self { syms: Vec::new(), codes: HashMap::new(), next: 0 };
        for (_, sym) in KEYS {
            map.code(sym);
        }
        // Comuns desde o começo: trocar o mapa no meio da digitação custa tempo.
        for c in (' '..='~').chain("áàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇñÑºª€".chars()) {
            map.code(&keysym(c));
        }
        map
    }

    /// Código (evdev) da tecla e se ela acabou de entrar no mapa.
    fn code(&mut self, sym: &str) -> (u32, bool) {
        if let Some(code) = self.codes.get(sym) {
            return (*code, false);
        }
        let index = if self.syms.len() < MAX_KEYS {
            self.syms.push(String::new());
            self.syms.len() - 1
        } else {
            // As teclas de `KEYS` ficam.
            self.next = (self.next + 1) % (MAX_KEYS - KEYS.len());
            self.next + KEYS.len()
        };
        self.codes.remove(&self.syms[index]);
        self.syms[index] = sym.into();
        self.codes.insert(sym.into(), index as u32 + 1);
        (index as u32 + 1, true)
    }

    fn xkb(&self) -> String {
        use std::fmt::Write;
        let (mut codes, mut syms) = (String::new(), String::new());
        for (i, sym) in self.syms.iter().enumerate() {
            let _ = writeln!(codes, "<K{i}> = {};", i + 9);
            let _ = writeln!(syms, "key <K{i}> {{ [ {sym} ] }};");
        }
        format!(
            "xkb_keymap {{\nxkb_keycodes \"kalango\" {{ minimum = 8; maximum = 255;\n{codes}}};\n\
             xkb_types \"kalango\" {{ include \"complete\" }};\n\
             xkb_compatibility \"kalango\" {{ include \"complete\" }};\n\
             xkb_symbols \"kalango\" {{\n{syms}}};\n}};\n"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separa_as_imagens_e_ignora_os_avisos_do_gravador() {
        let image = |body: &[u8]| [&AUD[..], body].concat();
        let (first, second) = (image(&[0xF0, 0, 0, 1, 0x65, 7, 7]), image(&[0xF0, 0, 0, 1, 0x41, 9]));
        let stream = [b"selected region 0,0 0x0\n", &first[..], &second[..]].concat();
        // Qualquer corte dá o mesmo resultado.
        for cut in 0..stream.len() {
            let mut units = Units::default();
            let mut got = units.push(&stream[..cut]);
            got.extend(units.push(&stream[cut..]));
            got.extend(units.flush());
            assert_eq!(got, [first.clone(), second.clone()], "corte em {cut}");
        }
        assert!(is_key(&first) && !is_key(&second));
        // Resto de uma imagem encerrada cedo demais não vira outra.
        let mut units = Units::default();
        units.push(&first);
        assert!(units.flush().is_some());
        assert!(units.push(&[1, 2, 3]).is_empty() && units.flush().is_none());
        assert_eq!(units.push(&[&second[..], &first[..]].concat()), [second]);
    }

    #[test]
    fn video_cabe_e_tem_lados_pares() {
        assert_eq!(video_size(2560, 1080), (1920, 810));
        assert_eq!(video_size(1366, 768), (1366, 768));
        assert_eq!(video_size(1080, 2400), (864, 1920));
        assert_eq!(video_size(3441, 1441), (1920, 804));
    }

    #[test]
    fn teclado_escreve_letras_novas_sem_perder_as_teclas_fixas() {
        let mut map = Keymap::new();
        assert!(map.syms.len() < MAX_KEYS);
        assert!(!map.code(&keysym('ç')).1);
        for i in 0..1000u32 {
            let c = char::from_u32(0x4E00 + i).unwrap();
            assert!(map.code(&keysym(c)).1);
        }
        assert_eq!(map.syms.len(), MAX_KEYS);
        assert_eq!(map.codes.len(), MAX_KEYS);
        assert!(KEYS.iter().all(|(_, sym)| !map.code(sym).1));
        assert!(map.xkb().contains("<K0> = 9;"));
    }
}
