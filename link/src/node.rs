//! O aparelho na rede: atende conexões, liga para os outros e pareia.
//!
//! Um desconhecido só consegue pedir pareamento, e só enquanto a pessoa está
//! com a página de parear aberta ([`Node::open_pairing`]). Qualquer outra
//! coisa exige que a chave provada no aperto de mão esteja em [`Peers`].

use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use crate::channel::{Channel, SHORT_TIMEOUT};
use crate::identity::{Identity, KEY_LEN};
use crate::invite::{self, Invite, SECRET_LEN};
use crate::message::{About, DeviceKind, Intent, Message, Platform, Reason, Text, FEATURES};
use crate::peers::{Peer, Peers};
use crate::session::{Offers, Session};
use crate::transfer::Incoming;
use crate::{lock, names, now, pairing, Error, Result};

/// Conexões ainda não reconhecidas ao mesmo tempo, no total e por endereço.
/// Com o total cheio sai a mais antiga, menos as que vêm do último endereço de
/// um pareado: ocupar as vagas não impede quem já é conhecido de voltar. As
/// sessões abertas não contam.
const MAX_STRANGERS: usize = 16;
const MAX_STRANGERS_PER_IP: usize = 4;
/// Sessões do mesmo aparelho; a mais antiga sai (o celular trocou de rede e a
/// conexão velha ainda não caiu).
const MAX_SESSIONS_PER_PEER: usize = 3;
/// Códigos mostrados a cada vez que a página de parear é aberta. Cada um é uma
/// chance em um milhão para um invasor.
const MAX_CODES: u8 = 3;
/// Prazo para cada endereço responder.
const DIAL_TIMEOUT: Duration = Duration::from_secs(3);

/// Decisões e avisos que cabem a quem usa a biblioteca (interface ou app).
///
/// Chamados de várias threads. `confirm_pairing` e `offer` podem esperar a
/// pessoa; os outros devem voltar logo e **não** enviar nada pela sessão na
/// mesma thread (é ela que lê a resposta).
pub trait Handler: Send + Sync + 'static {
    /// Alguém quer parear por código: mostrar o número, bem maior que o nome
    /// (que é o outro quem escolhe), e perguntar se é igual lá. Depois de 2
    /// minutos a resposta não vale mais.
    fn confirm_pairing(&self, name: &str, code: &str) -> bool;
    /// Um pedido de pareamento terminou, bem ou mal.
    fn pairing_ended(&self, _result: std::result::Result<&Peer, &Error>) {}
    /// Uma sessão abriu.
    fn connected(&self, _session: &Session) {}
    /// A sessão terminou.
    fn disconnected(&self, _peer: &Peer) {}
    /// O outro aparelho desfez o pareamento (já saiu da lista).
    fn forgotten(&self, _peer: &Peer) {}
    /// Chegou uma mensagem de texto. O mesmo `id` pode vir de novo.
    fn text(&self, from: &Peer, text: &Text);
    /// Oferta de arquivos: a pasta onde gravar ou o motivo da recusa.
    fn offer(&self, from: &Peer, offer: &Incoming) -> std::result::Result<PathBuf, Reason>;
    /// `done` bytes já gravados.
    fn progress(&self, _from: &Peer, _offer: &Incoming, _done: u64) {}
    /// A oferta terminou; `saved` tem os arquivos completos, mesmo em erro.
    fn finished(&self, from: &Peer, offer: &Incoming, saved: &[PathBuf], result: &Result<()>);
    /// Pedido para ver esta tela: perguntar à pessoa **sempre** e devolver a
    /// ligação com quem captura.
    #[cfg(unix)]
    fn screen(&self, _from: &Peer, _ask: &crate::screen::Ask) -> std::result::Result<crate::screen::Grant, Reason> {
        Err(Reason::Other)
    }
    /// O pedido de tela terminou, tenha começado ou não.
    #[cfg(unix)]
    fn screen_ended(&self, _from: &Peer, _ask: &crate::screen::Ask, _result: &Result<()>) {}
}

/// Página de parear aberta.
struct Window {
    /// Diferente a cada abertura: a resposta a uma pergunta antiga não vale.
    number: u64,
    until: Instant,
    secret: [u8; SECRET_LEN],
    codes_left: u8,
}

struct Shared {
    identity: Identity,
    peers: Peers,
    about: About,
    window: Mutex<Option<Window>>,
    /// Um código por vez: dois na tela confundiriam a pessoa.
    showing_code: Mutex<()>,
    strangers: Mutex<Vec<Waiting>>,
    offers: Offers,
    /// Numera janelas de pareamento e conexões.
    counter: AtomicU64,
    sessions: Mutex<Vec<Session>>,
}

/// Este aparelho; clones são o mesmo.
#[derive(Clone)]
pub struct Node(Arc<Shared>);

impl Node {
    /// Abre (ou cria) o aparelho com os dados em `dir`.
    pub fn open(dir: &Path, name: &str, kind: DeviceKind, platform: Platform) -> Result<Self> {
        Ok(Self(Arc::new(Shared {
            identity: Identity::load_or_create(dir)?,
            peers: Peers::new(dir),
            about: About {
                name: names::device(name),
                kind,
                platform,
                features: FEATURES.iter().map(|f| f.to_string()).collect(),
            },
            window: Mutex::default(),
            showing_code: Mutex::default(),
            strangers: Mutex::default(),
            offers: Offers::default(),
            counter: AtomicU64::new(1),
            sessions: Mutex::default(),
        })))
    }

    /// Identificador curto deste aparelho.
    pub fn id(&self) -> String {
        self.0.identity.id()
    }

    /// Aparelhos pareados.
    pub fn peers(&self) -> &Peers {
        &self.0.peers
    }

    pub(crate) fn offers(&self) -> Offers {
        self.0.offers.clone()
    }

    /// Sessão aberta mais recente com o aparelho.
    pub fn session(&self, id: &str) -> Option<Session> {
        lock(&self.0.sessions).iter().rev().find(|s| !s.is_closed() && s.peer().id() == id).cloned()
    }

    /// Como [`Node::session`], mas confere que o outro lado responde; as que não
    /// respondem são encerradas. Pode demorar alguns segundos.
    pub fn live_session(&self, id: &str) -> Option<Session> {
        loop {
            let session = self.session(id)?;
            if session.is_alive() {
                return Some(session);
            }
            session.close();
        }
    }

    /// Encerra todas as sessões; os pareamentos ficam.
    pub fn close_sessions(&self) {
        let open = lock(&self.0.sessions).clone();
        for session in open {
            session.close();
        }
    }

    /// Desfaz o pareamento: avisa o outro lado, se conectado, e corta as
    /// sessões na hora. `false` se o aparelho não estava pareado.
    pub fn forget(&self, id: &str) -> Result<bool> {
        let removed = self.peers().remove(id)?;
        let open: Vec<_> = lock(&self.0.sessions).iter().filter(|s| s.peer().id() == id).cloned().collect();
        for session in open {
            let _ = session.send(0, &Message::Forget);
            session.close();
        }
        Ok(removed)
    }

    // ------------------------------------------------------ modo de parear

    /// Aceita pareamentos por `duration` e devolve o convite para o QR code.
    ///
    /// Vale para um aparelho. O QR na tela deve ser trocado a cada 2 minutos
    /// com [`Node::renew_secret`]; fechar a página ou bloquear a tela deve
    /// chamar [`Node::close_pairing`].
    pub fn open_pairing(
        &self,
        duration: Duration,
        addresses: Vec<IpAddr>,
        port: u16,
        network: &str,
    ) -> Result<Invite> {
        let secret = invite::new_secret()?;
        let number = self.0.counter.fetch_add(1, Ordering::SeqCst);
        *lock(&self.0.window) =
            Some(Window { number, until: Instant::now() + duration, secret, codes_left: MAX_CODES });
        Ok(Invite {
            key: *self.0.identity.public(),
            secret,
            addresses,
            port,
            name: self.0.about.name.clone(),
            network: network.into(),
        })
    }

    /// Troca o segredo do QR sem mexer no prazo nem nos códigos já mostrados.
    /// `None` se a página já não aceita parear.
    pub fn renew_secret(&self) -> Result<Option<[u8; SECRET_LEN]>> {
        let secret = invite::new_secret()?;
        Ok(self.window().as_mut().map(|w| {
            w.secret = secret;
            secret
        }))
    }

    /// Volta a recusar pareamentos, inclusive um que espera a pessoa.
    pub fn close_pairing(&self) {
        *lock(&self.0.window) = None;
    }

    /// Página de parear, se aberta e no prazo.
    fn window(&self) -> MutexGuard<'_, Option<Window>> {
        let mut window = lock(&self.0.window);
        if window.as_ref().is_some_and(|w| Instant::now() >= w.until) {
            *window = None;
        }
        window
    }

    /// Gasta o segredo do convite: só o primeiro que o acerta entra.
    fn redeem(&self, secret: &[u8; SECRET_LEN]) -> bool {
        let mut window = self.window();
        let ok = window.as_ref().is_some_and(|w| pairing::same_secret(&w.secret, secret));
        if ok {
            *window = None;
        }
        ok
    }

    fn code_lock(&self) -> std::result::Result<MutexGuard<'_, ()>, Reason> {
        match self.0.showing_code.try_lock() {
            Ok(guard) => Ok(guard),
            // A interface falhou num pareamento anterior; a trava não guarda dados.
            Err(TryLockError::Poisoned(e)) => Ok(e.into_inner()),
            Err(TryLockError::WouldBlock) => Err(Reason::Busy),
        }
    }

    /// Autoriza mostrar mais um código na janela `number`.
    fn permit_code(&self, number: u64) -> std::result::Result<MutexGuard<'_, ()>, Reason> {
        let guard = self.code_lock()?;
        let mut window = self.window();
        let window = window.as_mut().filter(|w| w.number == number).ok_or(Reason::NotPairing)?;
        window.codes_left = window.codes_left.checked_sub(1).ok_or(Reason::NotPairing)?;
        Ok(guard)
    }

    /// A mesma página de parear continua aberta.
    fn window_open(&self, number: u64) -> bool {
        self.window().as_ref().is_some_and(|w| w.number == number)
    }

    /// Fecha a janela `number` para guardar o aparelho; só um consegue.
    fn claim_window(&self, number: u64) -> Result<()> {
        let mut window = self.window();
        if window.as_ref().is_none_or(|w| w.number != number) {
            return Err(Error::Refused(Reason::NotPairing));
        }
        *window = None;
        Ok(())
    }

    // ------------------------------------------------------------ atender

    /// Atende conexões para sempre, uma thread por conexão.
    pub fn serve(&self, listener: &TcpListener, handler: &Arc<dyn Handler>) {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                // Ex.: arquivos abertos demais; sem a pausa giraria à toa.
                thread::sleep(Duration::from_millis(200));
                continue;
            };
            let Some(stranger) = Stranger::admit(&self.0, &stream) else { continue };
            let (node, handler) = (self.clone(), handler.clone());
            // Sem thread disponível, a conexão é fechada e o serviço continua.
            let _ = thread::Builder::new().name("link-conexao".into()).spawn(move || {
                if let Err(e) = node.answer(stream, stranger, &handler) {
                    eprintln!("kalango-link: conexão encerrada: {e}");
                }
            });
        }
    }

    fn answer(&self, stream: TcpStream, stranger: Stranger, handler: &Arc<dyn Handler>) -> Result<()> {
        // Um prazo só para tudo até a pessoa ser chamada.
        let deadline = Instant::now() + SHORT_TIMEOUT;
        let address = stranger.ip;
        let mut channel = Channel::accept(stream, &self.0.identity, deadline)?;
        let Message::Hello { intent, about } = channel.recv(deadline)? else {
            return Err(Error::Protocol("esperava a apresentação".into()));
        };
        let known = self.peers().find(channel.remote_key())?;
        let window = self.window().as_ref().map(|w| w.number).filter(|_| intent == Intent::Pair);
        // Quem não é conhecido não fica sabendo nem o nome deste aparelho.
        let mine = if known.is_some() || window.is_some() { self.0.about.clone() } else { About::default() };
        channel.send(&Message::Welcome { paired: known.is_some(), about: mine })?;
        match (window, known) {
            (Some(window), _) => {
                let peer = new_peer(&channel, &about, address);
                self.answer_pairing(&mut channel, peer, window, stranger, deadline, handler.as_ref())
            }
            (None, _) if intent == Intent::Pair => {
                channel.send(&Message::Refuse { reason: Reason::NotPairing })?;
                Err(Error::Refused(Reason::NotPairing))
            }
            (None, Some(peer)) => {
                drop(stranger);
                self.run_session(self.start(channel, peer, about, address, false)?, handler)
            }
            (None, None) => Err(Error::NotPaired),
        }
    }

    fn answer_pairing(
        &self,
        channel: &mut Channel,
        peer: Peer,
        window: u64,
        stranger: Stranger,
        deadline: Instant,
        handler: &dyn Handler,
    ) -> Result<()> {
        match channel.recv(deadline)? {
            Message::PairSecret { secret } => {
                if !self.redeem(&secret) {
                    channel.send(&Message::Refuse { reason: Reason::NotPairing })?;
                    return Err(Error::Refused(Reason::NotPairing));
                }
                self.peers().add(peer.clone())?;
                handler.pairing_ended(Ok(&peer));
                channel.send(&Message::PairConfirm { ok: true })
            }
            Message::PairCode => {
                let mut shown = false;
                let result =
                    pairing::answer(channel, deadline, || self.permit_code(window), |code| {
                        shown = true;
                        // Esperando a pessoa, a conexão não é mais a mais antiga a sair.
                        drop(stranger);
                        handler.confirm_pairing(&peer.name, code) && self.window_open(window)
                    })
                    .and_then(|()| self.claim_window(window))
                    .and_then(|()| self.peers().add(peer.clone()));
                // Tentativa que nem chegou à tela não vira aviso.
                if shown {
                    handler.pairing_ended(result.as_ref().map(|()| &peer));
                }
                result
            }
            _ => Err(Error::Protocol("pareamento desconhecido".into())),
        }
    }

    // ----------------------------------------------------------- sessões

    fn start(
        &self,
        channel: Channel,
        peer: Peer,
        about: About,
        address: IpAddr,
        initiator: bool,
    ) -> Result<(Session, crate::channel::Receiver)> {
        let id = peer.id();
        self.peers().update(&id, |p| {
            p.seen_at = now();
            p.address = usable(address).or(p.address);
        })?;
        let (session, rx) = Session::new(channel, peer, about, initiator)?;
        let excess: Vec<_> = {
            let mut sessions = lock(&self.0.sessions);
            sessions.push(session.clone());
            let same = sessions.iter().filter(|s| !s.is_closed() && s.peer().id() == id);
            let excess = same.clone().count().saturating_sub(MAX_SESSIONS_PER_PEER);
            same.take(excess).cloned().collect()
        };
        for old in excess {
            old.close();
        }
        // Só agora o `forget` enxerga esta sessão: se ele rodou antes, o
        // aparelho já não está na lista e a sessão não pode valer.
        if self.peers().find(&session.peer().key)?.is_none() {
            self.end(&session);
            return Err(Error::NotPaired);
        }
        Ok((session, rx))
    }

    fn run_session(
        &self,
        (session, rx): (Session, crate::channel::Receiver),
        handler: &Arc<dyn Handler>,
    ) -> Result<()> {
        /// Encerra a sessão mesmo se o `handler` falhar no meio.
        struct End<'a>(&'a Node, &'a Session);
        impl Drop for End<'_> {
            fn drop(&mut self) {
                self.0.end(self.1);
            }
        }
        let end = End(self, &session);
        handler.connected(&session);
        let result = session.run(rx, self, handler);
        drop(end);
        handler.disconnected(session.peer());
        result
    }

    fn end(&self, session: &Session) {
        session.close();
        lock(&self.0.sessions).retain(|s| !s.is(session));
    }

    // -------------------------------------------------------------- ligar

    /// Liga para o primeiro endereço que responder. Com `expect`, só se
    /// apresenta a quem provar ter essa chave: o endereço pode ter passado
    /// para outro aparelho.
    fn dial(&self, addresses: &[SocketAddr], expect: Option<&[u8; KEY_LEN]>, intent: Intent) -> Result<Dialed> {
        let mut last = Error::Protocol("nenhum endereço para ligar".into());
        for address in addresses {
            let attempt = || {
                let stream = TcpStream::connect_timeout(address, DIAL_TIMEOUT)?;
                let deadline = Instant::now() + SHORT_TIMEOUT;
                let mut channel = Channel::connect(stream, &self.0.identity, deadline)?;
                if expect.is_some_and(|key| key != channel.remote_key()) {
                    return Err(Error::Protocol("quem atendeu foi outro aparelho".into()));
                }
                channel.send(&Message::Hello { intent, about: self.0.about.clone() })?;
                let Message::Welcome { paired, about } = channel.recv(deadline)? else {
                    return Err(Error::Protocol("esperava a apresentação".into()));
                };
                Ok(Dialed { channel, about, paired, address: address.ip(), deadline })
            };
            match attempt() {
                Ok(dialed) => return Ok(dialed),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Pareia pelo convite lido do QR code. Se ele chegou por um link (e não
    /// pelo leitor do app), pergunte antes "Conectar a X?".
    pub fn pair_with_invite(&self, invite: &Invite) -> Result<Peer> {
        let addresses: Vec<_> = invite.addresses.iter().map(|a| SocketAddr::new(*a, invite.port)).collect();
        let mut dialed = self.dial(&addresses, Some(&invite.key), Intent::Pair)?;
        pairing::send_secret(&mut dialed.channel, &invite.secret, dialed.deadline)?;
        self.save(&dialed)
    }

    /// Pareia por código com o aparelho no endereço; `confirm` recebe o nome e
    /// o código. Nunca repetir sem a pessoa pedir (ver [`pairing`]).
    pub fn pair_with_code(
        &self,
        address: impl ToSocketAddrs,
        confirm: impl FnOnce(&str, &str) -> bool,
    ) -> Result<Peer> {
        let _one = self.code_lock().map_err(Error::Refused)?;
        let addresses: Vec<_> = address.to_socket_addrs()?.collect();
        let mut dialed = self.dial(&addresses, None, Intent::Pair)?;
        let name = names::device(&dialed.about.name);
        pairing::call(&mut dialed.channel, dialed.deadline, |code| confirm(&name, code))?;
        self.save(&dialed)
    }

    fn save(&self, dialed: &Dialed) -> Result<Peer> {
        let peer = new_peer(&dialed.channel, &dialed.about, dialed.address);
        self.peers().add(peer.clone())?;
        Ok(peer)
    }

    /// Abre uma sessão com um aparelho pareado; ela atende os pedidos dele em
    /// segundo plano até [`Session::close`].
    pub fn connect(&self, address: impl ToSocketAddrs, id: &str, handler: &Arc<dyn Handler>) -> Result<Session> {
        let peer = self.peers().get(id)?.ok_or(Error::NotPaired)?;
        let addresses: Vec<_> = address.to_socket_addrs()?.collect();
        let dialed = self.dial(&addresses, Some(&peer.key), Intent::Session)?;
        if !dialed.paired {
            return Err(Error::NotPaired);
        }
        let started = self.start(dialed.channel, peer, dialed.about, dialed.address, true)?;
        let session = started.0.clone();
        let (node, handler) = (self.clone(), handler.clone());
        let spawned = thread::Builder::new().name("link-conexao".into()).spawn(move || {
            if let Err(e) = node.run_session(started, &handler) {
                eprintln!("kalango-link: conexão encerrada: {e}");
            }
        });
        if let Err(e) = spawned {
            session.close();
            return Err(e.into());
        }
        Ok(session)
    }
}

/// Conexão feita por este lado, já apresentada.
struct Dialed {
    channel: Channel,
    about: About,
    paired: bool,
    address: IpAddr,
    deadline: Instant,
}

fn new_peer(channel: &Channel, about: &About, address: IpAddr) -> Peer {
    let time = now();
    Peer {
        name: names::device(&about.name),
        kind: about.kind,
        platform: about.platform,
        key: *channel.remote_key(),
        mine: false,
        paired_at: time,
        seen_at: time,
        address: usable(address),
    }
}

/// Endereço que serve para ligar de volta: IPv4 na forma comum, e nada de
/// `fe80::`, que só vale junto com a placa de rede.
fn usable(address: IpAddr) -> Option<IpAddr> {
    match address.to_canonical() {
        IpAddr::V6(v6) if v6.is_unicast_link_local() => None,
        address => Some(address),
    }
}

/// Conexão que ainda não foi reconhecida.
struct Waiting {
    number: u64,
    ip: IpAddr,
    /// Vem do último endereço de um aparelho pareado.
    expected: bool,
    stream: TcpStream,
}

/// Vaga de um [`Waiting`], devolvida mesmo se a thread falhar.
struct Stranger {
    shared: Arc<Shared>,
    number: u64,
    ip: IpAddr,
}

impl Stranger {
    fn admit(shared: &Arc<Shared>, stream: &TcpStream) -> Option<Self> {
        let ip = stream.peer_addr().ok()?.ip().to_canonical();
        let stream = stream.try_clone().ok()?;
        let expected = shared.peers.list().is_ok_and(|l| l.iter().any(|p| p.address == Some(ip)));
        let mut waiting = lock(&shared.strangers);
        if waiting.iter().filter(|w| w.ip == ip).count() >= MAX_STRANGERS_PER_IP {
            return None;
        }
        if waiting.len() >= MAX_STRANGERS {
            let oldest = waiting.iter().position(|w| !w.expected)?;
            let _ = waiting.remove(oldest).stream.shutdown(Shutdown::Both);
        }
        let number = shared.counter.fetch_add(1, Ordering::SeqCst);
        waiting.push(Waiting { number, ip, expected, stream });
        Some(Self { shared: shared.clone(), number, ip })
    }
}

impl Drop for Stranger {
    fn drop(&mut self) {
        lock(&self.shared.strangers).retain(|w| w.number != self.number);
    }
}
