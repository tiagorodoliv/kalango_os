//! Tela de um aparelho vista (e controlada) em outro, dentro de uma sessão.
//!
//! Quem vê pede ([`Message::Screen`]); a pessoa do outro lado aceita e o vídeo
//! H.264 vem em quadros de dados, com os toques e teclas indo no sentido
//! contrário ([`Message::Input`]). Esta biblioteca não captura, não codifica e
//! não desenha: cada ponta entrega um [`UnixStream`] ligado a quem faz isso
//! (o serviço de captura do Android, a janela do PC...), com pacotes simples:
//! `u32` big-endian com o tamanho, 1 byte de tipo e o conteúdo.
//!
//! - [`VIDEO`] e [`VIDEO_KEY`]: uma imagem H.264 (Annex B); a segunda não
//!   depende das anteriores e traz SPS/PPS;
//! - [`CONTROL`]: um [`Control`] em JSON.
//!
//! Atraso importa mais que quadros: com [`MAX_LATE`] imagens sem confirmação,
//! as novas são descartadas e o vídeo recomeça numa que não dependa delas.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::channel::{MAX_CHUNK, PERSON_TIMEOUT};
use crate::message::{Message, Reason};
use crate::node::Handler;
use crate::peers::Peer;
use crate::session::{CancelToken, Event, Request, WINDOW};
use crate::{random, to_hex, Error, Result};

/// Pacote local: imagem que depende das anteriores.
pub const VIDEO: u8 = 0;
/// Pacote local: imagem completa.
pub const VIDEO_KEY: u8 = 1;
/// Pacote local: [`Control`] em JSON.
pub const CONTROL: u8 = 2;

/// Maior imagem comprimida.
const MAX_UNIT: usize = 2 * 1024 * 1024;
/// Maior texto digitado de uma vez.
const MAX_TEXT: usize = 4096;
/// Imagens enviadas e ainda não entregues a quem desenha.
const MAX_LATE: u32 = 4;
/// Toques que podem esperar em quem mostra: depois de uma engasgada da rede eles
/// chegam todos juntos, e a fila cheia derruba a conexão.
pub(crate) const INPUTS: usize = 1024;
/// Intervalo mínimo entre dois movimentos (um mouse pode dar 1000 por segundo).
const MOVE_EVERY: Duration = Duration::from_millis(8);
/// Uma sessão não dura para sempre: esquecida aberta, termina.
const LIMIT: Duration = Duration::from_secs(8 * 3600);
/// Bits do 1º byte de cada quadro de dados.
const LAST: u8 = 1;
const KEY: u8 = 2;

/// Fase de um toque (ou do botão esquerdo).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Down,
    Move,
    Up,
}

/// O que a pessoa fez em quem vê. Posições de 0 a 1 na imagem.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "i", rename_all = "kebab-case")]
pub enum Input {
    Touch { phase: Phase, x: f32, y: f32 },
    /// Botão direito (ou toque longo).
    Secondary { x: f32, y: f32 },
    /// Rolagem, em frações da altura da imagem (positivo = para baixo).
    Scroll { x: f32, y: f32, dx: f32, dy: f32 },
    Text { text: String },
    /// Tecla sem letra: ver a lista em `docs/dispositivos.md`.
    Key { key: String },
    /// Entrada de uma versão mais nova.
    #[serde(other)]
    Unknown,
}

impl Input {
    /// Valores que podem ir para quem injeta a entrada.
    fn valid(&self) -> bool {
        let unit = |v: &f32| (0.0..=1.0).contains(v);
        match self {
            Self::Touch { x, y, .. } | Self::Secondary { x, y } => unit(x) && unit(y),
            Self::Scroll { x, y, dx, dy } => unit(x) && unit(y) && dx.abs() <= 10.0 && dy.abs() <= 10.0,
            Self::Text { text } => text.len() <= MAX_TEXT && !text.contains('\0'),
            Self::Key { key } => key.len() <= 32 && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
            Self::Unknown => false,
        }
    }
}

/// Pacotes [`CONTROL`] trocados com quem captura ou desenha.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "c", rename_all = "kebab-case")]
pub enum Control {
    /// Aceito; `control` diz se os toques valem (para quem vê). Quem captura
    /// pode repetir quando isso muda (Acessibilidade do Android ligada depois);
    /// nunca passa do que a pessoa aceitou.
    Start { control: bool },
    /// Tamanho das próximas imagens (no começo e quando a tela gira).
    Size { width: u32, height: u32 },
    /// Mandar logo uma imagem completa (para quem captura).
    NeedKey,
    Input(Input),
    #[serde(other)]
    Unknown,
}

/// Pedido para ver a tela deste aparelho.
pub struct Ask {
    /// Identifica o pedido nas chamadas do [`Handler`].
    pub id: String,
    /// Quer também controlar.
    pub control: bool,
    /// Encerra (ou recusa) por este lado; muda sozinho quando o outro desiste.
    pub cancel: CancelToken,
}

/// Resposta da pessoa a um [`Ask`].
pub struct Grant {
    pub control: bool,
    /// Ligado a quem captura a tela.
    pub local: UnixStream,
}

/// Escreve um pacote local.
pub fn write_packet(mut local: &UnixStream, kind: u8, body: &[u8]) -> std::io::Result<()> {
    let mut packet = Vec::with_capacity(5 + body.len());
    packet.extend_from_slice(&(body.len() as u32).to_be_bytes());
    packet.push(kind);
    packet.extend_from_slice(body);
    local.write_all(&packet)
}

/// Escreve um [`Control`].
pub fn write_control(local: &UnixStream, control: &Control) -> std::io::Result<()> {
    write_packet(local, CONTROL, &serde_json::to_vec(control)?)
}

/// Lê um pacote local; erro também quando o outro lado fechou.
pub fn read_packet(mut local: &UnixStream) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    local.read_exact(&mut head)?;
    let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if size > MAX_UNIT {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; size];
    local.read_exact(&mut body)?;
    Ok((head[4], body))
}

// ------------------------------------------------------------------ ver

/// Pede a tela do outro aparelho e a repassa a `local` até alguém encerrar. No
/// fim, `local` ainda aceita escrita: quem chamou pode dizer o motivo.
pub(crate) fn view(request: &Request, control: bool, local: &UnixStream) -> Result<()> {
    request.send(&Message::Screen { control })?;
    let allowed = AtomicBool::new(false);
    thread::scope(|scope| {
        // Os toques saem por outra thread: esta pode esperar quem desenha. Já
        // antes da resposta, para saber se a janela fechou.
        let (sender, cancel, allowed) = (request.sender(), request.cancel_token(), &allowed);
        scope.spawn(move || {
            let mut moved: Option<Instant> = None;
            while let Ok((kind, body)) = read_packet(local) {
                let Ok(Control::Input(input)) = serde_json::from_slice(&body) else { continue };
                if matches!(input, Input::Touch { phase: Phase::Move, .. }) {
                    // O que se perde é só o caminho: soltar também traz a posição.
                    if moved.is_some_and(|m| m.elapsed() < MOVE_EVERY) {
                        continue;
                    }
                    moved = Some(Instant::now());
                }
                let pass = kind == CONTROL && allowed.load(Ordering::SeqCst) && input.valid();
                if pass && sender.send(&Message::Input(input)).is_err() {
                    break;
                }
            }
            // A janela fechou.
            cancel.cancel();
        });
        let result = match request.next(Instant::now() + PERSON_TIMEOUT) {
            Ok(Event::Message(Message::ScreenAccept { control: granted })) => {
                allowed.store(granted && control, Ordering::SeqCst);
                let result = watch(request, control, allowed, local);
                if result.is_err() {
                    // A janela fechada pode aparecer primeiro numa imagem que não
                    // coube nela: sem isto o outro lado seguiria transmitindo.
                    request.give_up();
                }
                result
            }
            Ok(Event::Message(Message::Refuse { reason })) => Err(Error::Refused(reason)),
            // Uma versão sem esta função.
            Ok(Event::Message(Message::Unsupported)) => Err(Error::Refused(Reason::Other)),
            Ok(_) => Err(Error::Protocol("resposta inesperada ao pedido da tela".into())),
            Err(e) => Err(e),
        };
        let _ = local.shutdown(Shutdown::Read);
        result
    })
}

fn watch(request: &Request, wanted: bool, allowed: &AtomicBool, local: &UnixStream) -> Result<()> {
    write_control(local, &Control::Start { control: allowed.load(Ordering::SeqCst) }).map_err(|_| Error::Cancelled)?;
    let deadline = Instant::now() + LIMIT;
    let mut unit = Vec::new();
    loop {
        match request.next(deadline)? {
            Event::Message(Message::ScreenSize { width, height }) => {
                if !(16..=8192).contains(&width) || !(16..=8192).contains(&height) {
                    return Err(Error::Protocol("tamanho de tela inválido".into()));
                }
                write_control(local, &Control::Size { width, height }).map_err(|_| Error::Cancelled)?;
            }
            Event::Data(data) => {
                let Some((flags, chunk)) = data.split_first() else { continue };
                if unit.len() + chunk.len() > MAX_UNIT {
                    return Err(Error::Protocol("imagem grande demais".into()));
                }
                unit.extend_from_slice(chunk);
                if flags & LAST != 0 {
                    let kind = if flags & KEY != 0 { VIDEO_KEY } else { VIDEO };
                    write_packet(local, kind, &unit).map_err(|_| Error::Cancelled)?;
                    unit.clear();
                    request.send(&Message::Ack { frames: 1 })?;
                }
            }
            Event::Message(Message::ScreenAccept { control }) => {
                let control = control && wanted;
                allowed.store(control, Ordering::SeqCst);
                write_control(local, &Control::Start { control }).map_err(|_| Error::Cancelled)?;
            }
            Event::Message(Message::Done) => return Ok(()),
            Event::Message(_) => {}
        }
    }
}

// -------------------------------------------------------------- mostrar

/// Atende um pedido de tela do começo ao fim.
pub(crate) fn host(request: &Request, peer: &Peer, control: bool, handler: &dyn Handler) {
    let Ok(id) = random::<8>().map(|r| to_hex(&r)) else { return };
    let ask = Ask { id, control, cancel: request.cancel_token() };
    let result = match handler.screen(peer, &ask) {
        Ok(grant) => share(request, grant.control && control, &grant.local),
        Err(reason) => {
            let _ = request.send(&Message::Refuse { reason });
            Err(Error::Refused(reason))
        }
    };
    handler.screen_ended(peer, &ask, &result);
}

fn share(request: &Request, control: bool, local: &UnixStream) -> Result<()> {
    let result = (|| {
        // Pode ter desistido enquanto a pessoa decidia.
        request.check()?;
        request.send(&Message::ScreenAccept { control })?;
        let late = AtomicU32::new(0);
        let allowed = AtomicBool::new(control);
        thread::scope(|scope| {
            let (sender, cancel) = (request.sender(), request.cancel_token());
            let (late_there, allowed_there) = (&late, &allowed);
            scope.spawn(move || {
                let _ = forward(local, late_there, (control, allowed_there), |m| sender.send(m), |d| sender.send_data(d));
                // A captura parou (a pessoa encerrou) ou a conexão caiu.
                cancel.cancel();
            });
            let result = obey(request, &allowed, local, &late);
            // O fim pode aparecer primeiro num toque que a captura não leu.
            request.give_up();
            let _ = local.shutdown(Shutdown::Both);
            result
        })
    })();
    // Também quando nem começou: quem captura precisa saber.
    let _ = local.shutdown(Shutdown::Both);
    result
}

/// Confirmações e toques de quem vê.
fn obey(request: &Request, allowed: &AtomicBool, local: &UnixStream, late: &AtomicU32) -> Result<()> {
    let deadline = Instant::now() + LIMIT;
    loop {
        match request.next(deadline)? {
            Event::Message(Message::Ack { frames }) => {
                #[allow(deprecated)] // `try_update` só existe nos Rust mais novos
                late.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(frames))
                    .map_err(|_| Error::Protocol("confirmação a mais".into()))?;
            }
            Event::Message(Message::Input(input)) if allowed.load(Ordering::SeqCst) && input.valid() => {
                write_control(local, &Control::Input(input)).map_err(|_| Error::Cancelled)?;
            }
            Event::Message(_) => {}
            Event::Data(_) => return Err(Error::Protocol("dados fora de hora".into())),
        }
    }
}

/// Vídeo de quem captura para a rede, sem deixar atraso acumular. `control` é o
/// que a pessoa aceitou e o que vale agora.
fn forward(
    local: &UnixStream,
    late: &AtomicU32,
    control: (bool, &AtomicBool),
    send: impl Fn(&Message) -> Result<()>,
    send_data: impl Fn(&[u8]) -> Result<()>,
) -> Result<()> {
    // Sem uma imagem completa antes, as outras não servem.
    let mut waiting_key = true;
    let mut asked = Instant::now();
    loop {
        let (kind, unit) = read_packet(local)?;
        if kind == CONTROL {
            match serde_json::from_slice(&unit) {
                Ok(Control::Size { width, height }) => {
                    send(&Message::ScreenSize { width, height })?;
                    waiting_key = true;
                }
                Ok(Control::Start { control: now }) => {
                    let now = now && control.0;
                    control.1.store(now, Ordering::SeqCst);
                    send(&Message::ScreenAccept { control: now })?;
                }
                _ => {}
            }
            continue;
        }
        let key = kind == VIDEO_KEY;
        let chunks = unit.len().div_ceil(MAX_CHUNK - 1);
        let room = late.load(Ordering::SeqCst) < MAX_LATE && chunks <= WINDOW / MAX_LATE as usize;
        if unit.is_empty() || !room || (waiting_key && !key) {
            if !waiting_key || asked.elapsed() > Duration::from_secs(1) {
                write_control(local, &Control::NeedKey)?;
                asked = Instant::now();
            }
            waiting_key = true;
            continue;
        }
        waiting_key = false;
        late.fetch_add(1, Ordering::SeqCst);
        let mut frame = Vec::with_capacity(MAX_CHUNK);
        for (i, chunk) in unit.chunks(MAX_CHUNK - 1).enumerate() {
            frame.clear();
            frame.push(if i + 1 == chunks { LAST } else { 0 } | if key { KEY } else { 0 });
            frame.extend_from_slice(chunk);
            send_data(&frame)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entrada_estranha_nao_passa() {
        let ok = |json: &str| serde_json::from_str::<Input>(json).is_ok_and(|i| i.valid());
        assert!(ok(r#"{"i":"touch","phase":"down","x":0.5,"y":1.0}"#));
        assert!(ok(r#"{"i":"key","key":"page-up"}"#));
        assert!(!ok(r#"{"i":"touch","phase":"down","x":1.5,"y":0}"#));
        assert!(!ok(r#"{"i":"scroll","x":0,"y":0,"dx":0,"dy":1e30}"#));
        assert!(!ok(r#"{"i":"key","key":"a; rm"}"#));
        assert!(!ok(r#"{"i":"holograma","z":1}"#));
    }

    #[test]
    fn atraso_descarta_ate_a_proxima_imagem_completa() {
        let (source, local) = UnixStream::pair().unwrap();
        for kind in [VIDEO, VIDEO_KEY, VIDEO, VIDEO, VIDEO, VIDEO, VIDEO_KEY] {
            write_packet(&source, kind, &[kind; 10]).unwrap();
        }
        source.shutdown(Shutdown::Write).unwrap();
        let sent = std::cell::RefCell::new(Vec::new());
        let late = AtomicU32::new(0);
        let _ = forward(&local, &late, (false, &AtomicBool::new(false)), |_| Ok(()), |d| {
            sent.borrow_mut().push(d[0]);
            Ok(())
        });
        // A 1ª não serve sozinha; depois de 4 sem confirmação, nada mais sai.
        assert_eq!(*sent.borrow(), [LAST | KEY, LAST, LAST, LAST]);
        let (kind, body) = read_packet(&source).unwrap();
        assert_eq!((kind, serde_json::from_slice(&body).unwrap()), (CONTROL, Control::NeedKey));
    }
}
