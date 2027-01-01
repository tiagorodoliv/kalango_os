//! Sessão com um aparelho pareado: vários pedidos ao mesmo tempo, nos dois
//! sentidos, numa conexão só.
//!
//! Os dois sentidos importam por causa do iPhone, que não atende conexões em
//! segundo plano: ele liga, e o computador envia por ali. Cada pedido tem um
//! número (ímpar de quem ligou, par de quem atendeu), então uma mensagem não
//! espera um vídeo terminar.
//!
//! Uma thread só lê e nunca escreve na rede nem espera a pessoa; se esperasse,
//! os dois lados poderiam travar um esperando o outro. As respostas dela saem
//! por outra thread, que também manda o sinal de vida.

use std::collections::HashMap;
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::mpsc::{sync_channel, Receiver as Queue, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::channel::{self, Channel, Frame, Sender, LIMIT_PAIRED};
use crate::identity::KEY_LEN;
use crate::message::{About, Message, Reason, Text};
use crate::node::{Handler, Node};
use crate::peers::Peer;
use crate::{lock, now, random, to_hex, transfer, Error, Result};

/// Intervalo do sinal de vida.
const PING: Duration = Duration::from_secs(20);
/// Sem nada do outro lado por tanto tempo = conexão perdida.
const DEAD: Duration = Duration::from_secs(60);
/// De quanto em quanto se confere se o aparelho ainda está pareado.
const RECHECK: Duration = Duration::from_secs(2);
/// Prazo para uma resposta automática do outro aparelho.
pub(crate) const REPLY: Duration = Duration::from_secs(30);
/// Prazo de [`Session::is_alive`].
const PROBE: Duration = Duration::from_secs(3);
/// Pedaços de arquivo em trânsito por pedido (cerca de 4 MB): quem recebe
/// nunca guarda mais que isso na memória, mesmo com o disco lento.
pub(crate) const WINDOW: usize = 64;
/// Fila de um pedido: a janela e as mensagens que acompanham os dados.
const QUEUE: usize = WINDOW + 8;
/// Ofertas do mesmo aparelho atendidas ao mesmo tempo.
const MAX_INCOMING: usize = 4;

/// Botão de cancelar de um envio ou recebimento; clones são o mesmo botão.
#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicU8>);

impl CancelToken {
    /// Cancela por este lado.
    pub fn cancel(&self) {
        let _ = self.0.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// Já foi cancelado, por qualquer lado: a interface pode fechar a pergunta.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst) != 0
    }

    fn cancelled_there(&self) {
        let _ = self.0.compare_exchange(0, 2, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// Cancelado por este lado e o outro ainda não sabe (só diz sim uma vez).
    fn must_tell(&self) -> bool {
        self.0.compare_exchange(1, 3, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }
}

/// O que chega para um pedido em andamento.
pub(crate) enum Event {
    Message(Message),
    Data(Vec<u8>),
}

struct Entry {
    queue: SyncSender<Event>,
    cancel: CancelToken,
}

struct Inner {
    tx: Mutex<Sender>,
    stream: TcpStream,
    peer: Peer,
    about: About,
    initiator: bool,
    next_id: AtomicU32,
    /// Pedidos em andamento; `None` depois de encerrada.
    requests: Mutex<Option<HashMap<u32, Entry>>>,
    /// Respostas da thread de leitura, enviadas por outra.
    outbox: SyncSender<(u32, Message)>,
    closed: AtomicBool,
}

/// Sessão aberta com um aparelho pareado; clones são a mesma sessão.
#[derive(Clone)]
pub struct Session(Arc<Inner>);

impl Session {
    /// Cria a sessão; quem chama deve pôr [`Session::run`] para rodar.
    pub(crate) fn new(channel: Channel, peer: Peer, about: About, initiator: bool) -> Result<(Self, channel::Receiver)> {
        let Channel { tx, rx, .. } = channel;
        let (outbox, replies) = sync_channel(64);
        let session = Self(Arc::new(Inner {
            stream: tx.stream()?,
            tx: Mutex::new(tx),
            peer,
            about,
            initiator,
            next_id: AtomicU32::new(if initiator { 1 } else { 2 }),
            requests: Mutex::new(Some(HashMap::new())),
            outbox,
            closed: AtomicBool::new(false),
        }));
        let s = session.clone();
        thread::Builder::new().name("link-respostas".into()).spawn(move || s.reply_loop(&replies))?;
        Ok((session, rx))
    }

    /// Com quem é a sessão (dados de quando ela abriu).
    pub fn peer(&self) -> &Peer {
        &self.0.peer
    }

    /// O outro aparelho sabe fazer `feature` (ver [`crate::message::FEATURES`]).
    pub fn supports(&self, feature: &str) -> bool {
        self.0.about.features.iter().any(|f| f == feature)
    }

    /// A sessão terminou.
    pub fn is_closed(&self) -> bool {
        self.0.closed.load(Ordering::SeqCst)
    }

    /// Pergunta ao outro lado se ele ainda está lá; bloqueia até [`PROBE`]. Um
    /// celular suspenso não avisa que saiu, e a sessão parece aberta por até
    /// [`DEAD`].
    pub fn is_alive(&self) -> bool {
        // Todo aparelho, mesmo de uma versão antiga, responde a um pedido que
        // não conhece dizendo que não conhece.
        let Ok(request) = self.request(CancelToken::default()) else { return false };
        request.send(&Message::Unsupported).is_ok() && request.next(Instant::now() + PROBE).is_ok()
    }

    /// Encerra a conexão; os pedidos em andamento falham com [`Error::Closed`].
    pub fn close(&self) {
        if !self.0.closed.swap(true, Ordering::SeqCst) {
            let _ = self.0.stream.shutdown(Shutdown::Both);
            // Descartar as filas acorda quem espera por elas; o cancelamento
            // fecha as perguntas que ainda estão na tela.
            for entry in lock(&self.0.requests).take().unwrap_or_default().values() {
                entry.cancel.cancelled_there();
            }
            // Acorda a thread de respostas para ela sair.
            let _ = self.0.outbox.try_send((0, Message::Ping));
        }
    }

    /// Mesma sessão (e não outra com o mesmo aparelho).
    pub(crate) fn is(&self, other: &Session) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Cria uma mensagem de texto com id e hora.
    pub fn new_text(body: &str) -> Result<Text> {
        Ok(Text { id: to_hex(&random::<16>()?), body: body.into(), time: now() })
    }

    /// Envia uma mensagem de texto e espera a confirmação de entrega.
    ///
    /// Se falhar, a mesma [`Text`] pode ser reenviada em outra sessão.
    pub fn send_text(&self, text: &Text) -> Result<()> {
        let request = self.request(CancelToken::default())?;
        request.send(&Message::Text(text.clone()))?;
        match request.next(Instant::now() + REPLY)? {
            Event::Message(Message::Done) => Ok(()),
            _ => Err(Error::Protocol("mensagem não confirmada".into())),
        }
    }

    /// Envia arquivos; bloqueia até o fim. `progress` recebe (enviados, total)
    /// em bytes e `cancel` interrompe de outra thread.
    pub fn send_files(
        &self,
        paths: &[std::path::PathBuf],
        cancel: &CancelToken,
        progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        transfer::send(&self.request(cancel.clone())?, paths, progress)
    }

    /// Vê a tela do outro aparelho (ver [`crate::screen`]); bloqueia até o fim.
    #[cfg(unix)]
    pub fn view_screen(&self, control: bool, cancel: &CancelToken, local: &std::os::unix::net::UnixStream) -> Result<()> {
        crate::screen::view(&self.request(cancel.clone())?, control, local)
    }

    pub(crate) fn send(&self, id: u32, message: &Message) -> Result<()> {
        self.write(|tx| tx.message(id, message))
    }

    fn write(&self, f: impl FnOnce(&mut Sender) -> Result<()>) -> Result<()> {
        let result = {
            let mut tx = lock(&self.0.tx);
            if self.is_closed() {
                return Err(Error::Closed);
            }
            f(&mut tx)
        };
        // Um pacote pela metade desalinha tudo que viria depois.
        if matches!(result, Err(Error::Io(_) | Error::Crypto(_) | Error::Closed)) {
            self.close();
        }
        result
    }

    /// Abre um pedido deste lado.
    fn request(&self, cancel: CancelToken) -> Result<Request> {
        let id = self.0.next_id.fetch_add(2, Ordering::SeqCst);
        self.register(id, cancel, QUEUE)
    }

    fn register(&self, id: u32, cancel: CancelToken, room: usize) -> Result<Request> {
        let (queue, events) = sync_channel(room);
        lock(&self.0.requests).as_mut().ok_or(Error::Closed)?.insert(id, Entry { queue, cancel: cancel.clone() });
        Ok(Request { session: self.clone(), id, events, cancel })
    }

    fn reply_loop(&self, replies: &Queue<(u32, Message)>) {
        while !self.is_closed() {
            let (id, message) = match replies.recv_timeout(PING) {
                Ok(reply) => reply,
                Err(RecvTimeoutError::Timeout) => (0, Message::Ping),
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if self.send(id, &message).is_err() {
                return;
            }
        }
    }

    /// Responde sem esperar a rede (chamado pela thread de leitura).
    fn reply(&self, id: u32, message: Message) -> Result<()> {
        // Fila cheia: o outro lado pede sem ler as respostas.
        self.0.outbox.try_send((id, message)).map_err(|_| Error::Closed)
    }

    /// Lê a conexão até ela terminar.
    pub(crate) fn run(&self, mut rx: channel::Receiver, node: &Node, handler: &Arc<dyn Handler>) -> Result<()> {
        let (mut alive, mut checked) = (Instant::now(), Instant::now());
        let result = loop {
            match rx.frame((checked + RECHECK).min(alive + DEAD), LIMIT_PAIRED) {
                Ok(frame) => {
                    alive = Instant::now();
                    if let Err(e) = self.dispatch(frame, node, handler) {
                        break Err(e);
                    }
                }
                Err(Error::Timeout) if alive.elapsed() < DEAD => {}
                Err(Error::Closed) => break Ok(()),
                // Encerrada por este lado.
                Err(_) if self.is_closed() => break Ok(()),
                Err(e) => break Err(e),
            }
            if checked.elapsed() >= RECHECK {
                if let Err(e) = self.still_paired(node) {
                    break Err(e);
                }
                checked = Instant::now();
            }
        };
        self.close();
        result
    }

    /// O cadastro atual do aparelho; erro se o pareamento foi desfeito.
    fn still_paired(&self, node: &Node) -> Result<Peer> {
        node.peers().find(&self.0.peer.key)?.ok_or(Error::NotPaired)
    }

    fn dispatch(&self, frame: Frame, node: &Node, handler: &Arc<dyn Handler>) -> Result<()> {
        let (id, event) = match frame {
            Frame::Data(id, data) => (id, Event::Data(data)),
            Frame::Message(id, json) => (id, Event::Message(channel::parse(&json)?)),
        };
        if let Some(entry) = lock(&self.0.requests).as_ref().ok_or(Error::Closed)?.get(&id) {
            if matches!(event, Event::Message(Message::Cancel)) {
                entry.cancel.cancelled_there();
                return Ok(());
            }
            // Quem respeita a janela nunca enche a fila. Pedido que acabou
            // agora mesmo: o que sobrou dele é ignorado.
            return match entry.queue.try_send(event) {
                Err(std::sync::mpsc::TrySendError::Full(_)) => {
                    Err(Error::Protocol("dados além do combinado".into()))
                }
                _ => Ok(()),
            };
        }
        let Event::Message(message) = event else { return Ok(()) };
        if message == Message::Forget {
            node.peers().remove(&self.0.peer.id())?;
            handler.forgotten(&self.0.peer);
            return Err(Error::NotPaired);
        }
        // Só abre pedido quem usa os seus números; o resto é sobra de pedidos
        // já terminados.
        if id == 0 || (id % 2 == 1) == self.0.initiator {
            return Ok(());
        }
        match message {
            Message::Text(text) => {
                handler.text(&self.still_paired(node)?, &text);
                self.reply(id, Message::Done)
            }
            Message::Offer { files } => {
                let peer = self.still_paired(node)?;
                let Some(offer) = transfer::Incoming::new(files) else {
                    return self.reply(id, Message::Refuse { reason: Reason::TooMuch });
                };
                let Some(slot) = Slot::take(node, &peer) else {
                    return self.reply(id, Message::Refuse { reason: Reason::Busy });
                };
                let request = self.register(id, offer.cancel.clone(), QUEUE)?;
                let handler = handler.clone();
                thread::Builder::new().name("link-recebendo".into()).spawn(move || {
                    let _slot = slot;
                    transfer::receive(&request, &peer, &offer, handler.as_ref());
                })?;
                Ok(())
            }
            #[cfg(unix)]
            Message::Screen { control } => {
                let peer = self.still_paired(node)?;
                if !peer.mine {
                    return self.reply(id, Message::Refuse { reason: Reason::NotMine });
                }
                let Some(slot) = Slot::take(node, &peer) else {
                    return self.reply(id, Message::Refuse { reason: Reason::Busy });
                };
                let request = self.register(id, CancelToken::default(), crate::screen::INPUTS)?;
                let handler = handler.clone();
                thread::Builder::new().name("link-tela".into()).spawn(move || {
                    let _slot = slot;
                    crate::screen::host(&request, &peer, control, handler.as_ref());
                })?;
                Ok(())
            }
            Message::Unsupported => self.reply(id, Message::Unsupported),
            _ => Ok(()),
        }
    }
}

/// Vaga de uma oferta em andamento, devolvida mesmo se a thread falhar.
///
/// Conta por aparelho, e não por sessão: conectar, oferecer e cair em laço
/// encheria a tela de perguntas.
struct Slot {
    offers: Offers,
    key: [u8; KEY_LEN],
}

/// Ofertas em andamento de cada aparelho.
pub(crate) type Offers = Arc<Mutex<HashMap<[u8; KEY_LEN], usize>>>;

impl Slot {
    fn take(node: &Node, peer: &Peer) -> Option<Self> {
        let offers = node.offers();
        let mut count = lock(&offers);
        let open = count.entry(peer.key).or_default();
        if *open >= MAX_INCOMING {
            return None;
        }
        *open += 1;
        drop(count);
        Some(Self { offers, key: peer.key })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut count = lock(&self.offers);
        if let Some(open) = count.get_mut(&self.key) {
            *open -= 1;
            if *open == 0 {
                count.remove(&self.key);
            }
        }
    }
}

/// Só o envio de um [`Request`], para outra thread.
#[cfg(unix)]
pub(crate) struct RequestSender {
    session: Session,
    id: u32,
}

#[cfg(unix)]
impl RequestSender {
    pub fn send(&self, message: &Message) -> Result<()> {
        self.session.send(self.id, message)
    }

    pub fn send_data(&self, data: &[u8]) -> Result<()> {
        self.session.write(|tx| tx.data(self.id, data))
    }
}

/// Um pedido em andamento, visto pela thread que cuida dele.
pub(crate) struct Request {
    session: Session,
    id: u32,
    events: Queue<Event>,
    cancel: CancelToken,
}

impl Request {
    pub fn send(&self, message: &Message) -> Result<()> {
        self.session.send(self.id, message)
    }

    pub fn send_data(&self, data: &[u8]) -> Result<()> {
        self.session.write(|tx| tx.data(self.id, data))
    }

    #[cfg(unix)]
    pub fn sender(&self) -> RequestSender {
        RequestSender { session: self.session.clone(), id: self.id }
    }

    #[cfg(unix)]
    pub fn cancel_token(&self) -> CancelToken {
        self.cancel.clone()
    }

    /// Erro se alguém cancelou; se foi este lado, avisa o outro.
    pub fn check(&self) -> Result<()> {
        if !self.cancel.is_cancelled() {
            return Ok(());
        }
        if self.cancel.must_tell() {
            let _ = self.send(&Message::Cancel);
        }
        Err(Error::Cancelled)
    }

    /// Desiste por este lado e avisa o outro, se nenhum dos dois encerrou antes.
    pub fn give_up(&self) {
        self.cancel.cancel();
        let _ = self.check();
    }

    /// O que já chegou, sem esperar.
    pub fn try_next(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// Espera a próxima resposta, o cancelamento ou o prazo.
    pub fn next(&self, deadline: Instant) -> Result<Event> {
        loop {
            self.check()?;
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                // O outro lado pode fechar a pergunta que ainda mostra.
                self.give_up();
                return Err(Error::Timeout);
            }
            // Fatias curtas para notar o cancelamento.
            match self.events.recv_timeout(left.min(Duration::from_millis(100))) {
                Ok(event) => return Ok(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Closed),
            }
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        if let Some(requests) = lock(&self.session.0.requests).as_mut() {
            requests.remove(&self.id);
        }
    }
}
