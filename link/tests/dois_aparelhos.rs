//! Dois aparelhos de verdade conversando pelo loopback, e os ataques achados
//! na revisão de segurança de 2026-12-30 (cada um com o seu teste).

use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kalango_link::channel::Channel;
use kalango_link::identity::Identity;
use kalango_link::message::{About, DeviceKind, FileInfo, Intent, Message, Platform, Reason, Text};
use kalango_link::node::{Handler, Node};
use kalango_link::peers::Peer;
use kalango_link::screen::{self, Ask, Control, Grant, Input, Phase};
use kalango_link::session::{CancelToken, Session};
use kalango_link::transfer::Incoming;
use kalango_link::{Error, Result};

const WINDOW: Duration = Duration::from_secs(60);

/// Pasta temporária apagada no fim do teste.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("kalango-link-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Self(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Interface de mentira: responde sozinha e anota o que viu.
#[derive(Default)]
struct Screen {
    refuse_pairing: bool,
    /// Falha (panic) na primeira pergunta.
    crash: AtomicBool,
    downloads: Option<PathBuf>,
    /// Demora da pessoa para responder a uma oferta.
    think: Duration,
    codes: Mutex<Vec<String>>,
    texts: Mutex<Vec<String>>,
    offered: Mutex<Vec<String>>,
    /// Fim de cada oferta: quantos arquivos completos e o erro.
    finished: Mutex<VecDeque<(usize, Option<String>)>>,
    forgotten: AtomicBool,
    /// Falha (panic) ao receber um texto.
    crash_on_text: bool,
    /// Perguntas de arquivos abertas agora.
    asking: AtomicUsize,
    /// A tela pode ser vista: a ponta de quem "captura" fica aqui.
    show_screen: bool,
    capture: Mutex<Option<UnixStream>>,
    /// Como cada pedido de tela terminou.
    screens_ended: Mutex<Vec<bool>>,
}

impl Handler for Screen {
    fn confirm_pairing(&self, _: &str, code: &str) -> bool {
        self.codes.lock().unwrap().push(code.into());
        assert!(!self.crash.swap(false, Ordering::SeqCst), "falha de mentira na interface");
        !self.refuse_pairing
    }
    fn text(&self, from: &Peer, text: &Text) {
        assert!(!self.crash_on_text, "falha de mentira na interface");
        self.texts.lock().unwrap().push(format!("{}: {}", from.name, text.body));
    }
    fn offer(&self, _: &Peer, offer: &Incoming) -> std::result::Result<PathBuf, Reason> {
        self.offered.lock().unwrap().extend(offer.files.iter().map(|f| f.name.clone()));
        self.asking.fetch_add(1, Ordering::SeqCst);
        let start = Instant::now();
        while start.elapsed() < self.think && !offer.cancel.is_cancelled() {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.asking.fetch_sub(1, Ordering::SeqCst);
        self.downloads.clone().ok_or(Reason::Declined)
    }
    fn finished(&self, _: &Peer, _: &Incoming, saved: &[PathBuf], result: &Result<()>) {
        self.finished.lock().unwrap().push_back((saved.len(), result.as_ref().err().map(|e| e.to_string())));
    }
    fn screen(&self, _: &Peer, ask: &Ask) -> std::result::Result<Grant, Reason> {
        if !self.show_screen {
            return Err(Reason::Declined);
        }
        let (local, capture) = UnixStream::pair().unwrap();
        *self.capture.lock().unwrap() = Some(capture);
        Ok(Grant { control: ask.control, local })
    }
    fn screen_ended(&self, _: &Peer, _: &Ask, result: &Result<()>) {
        self.screens_ended.lock().unwrap().push(result.is_ok());
    }
    fn forgotten(&self, _: &Peer) {
        self.forgotten.store(true, Ordering::SeqCst);
    }
}

struct Pc {
    node: Node,
    addr: SocketAddr,
    screen: Arc<Screen>,
}

impl Pc {
    fn start(dir: &Dir, screen: Screen) -> Self {
        let node = Node::open(&dir.0.join("pc"), "PC", DeviceKind::Desktop, Platform::Kalangos).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let screen = Arc::new(screen);
        let (n, h) = (node.clone(), screen.clone() as Arc<dyn Handler>);
        std::thread::spawn(move || n.serve(&listener, &h));
        Self { node, addr, screen }
    }

    fn open_pairing(&self) -> kalango_link::invite::Invite {
        self.node.open_pairing(WINDOW, vec![self.addr.ip()], self.addr.port(), "").unwrap()
    }

    /// Conexão crua de um invasor, já apresentada.
    fn raw(&self, identity: &Identity, intent: Intent) -> (Channel, Message) {
        let mut c = Channel::connect(TcpStream::connect(self.addr).unwrap(), identity, soon()).unwrap();
        c.send(&Message::Hello { intent, about: About { name: "x".into(), ..About::default() } }).unwrap();
        let welcome = c.recv(soon()).unwrap();
        (c, welcome)
    }
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

fn phone(dir: &Dir) -> Node {
    Node::open(&dir.0.join("celular"), "Celular", DeviceKind::Phone, Platform::Android).unwrap()
}

/// Espera algo que acontece em outra thread.
fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(8);
    while !ok() {
        assert!(Instant::now() < limit, "não aconteceu: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// PC e celular pareados, com uma sessão aberta pelo celular.
fn paired(dir: &Dir, pc: Screen, phone_screen: Screen) -> (Pc, Node, Session, Arc<Screen>) {
    let pc = Pc::start(dir, pc);
    let phone = phone(dir);
    let peer = phone.pair_with_invite(&pc.open_pairing()).unwrap();
    let screen = Arc::new(phone_screen);
    let session = phone.connect(pc.addr, &peer.id(), &(screen.clone() as Arc<dyn Handler>)).unwrap();
    wait("sessão no PC", || pc.node.session(&phone.id()).is_some());
    (pc, phone, session, screen)
}

fn downloads(dir: &Dir, name: &str) -> Screen {
    let d = dir.0.join(name);
    fs::create_dir_all(&d).unwrap();
    Screen { downloads: Some(d), ..Screen::default() }
}

fn count(dir: &Path) -> usize {
    fs::read_dir(dir).unwrap().count()
}

fn file(dir: &Dir, name: &str, size: usize) -> (PathBuf, Vec<u8>) {
    let data: Vec<u8> = (0..size as u32).map(|i| (i % 251) as u8).collect();
    let path = dir.0.join(name);
    fs::write(&path, &data).unwrap();
    (path, data)
}

// ------------------------------------------------------------- uso normal

#[test]
fn qr_pareia_uma_vez_e_so_no_aparelho_certo() {
    let dir = Dir::new("qr");
    let pc = Pc::start(&dir, Screen::default());
    let phone = phone(&dir);
    let invite = pc.open_pairing();

    // Chave de outro computador: o celular nem se apresenta.
    let mut fake = invite.clone();
    fake.key = [9; 32];
    assert!(phone.pair_with_invite(&fake).is_err());
    // Segredo errado (QR vencido).
    let mut old = invite.clone();
    old.secret[0] ^= 1;
    assert!(matches!(phone.pair_with_invite(&old), Err(Error::Refused(Reason::NotPairing))));
    assert!(phone.peers().list().unwrap().is_empty() && pc.node.peers().list().unwrap().is_empty());

    assert_eq!(phone.pair_with_invite(&invite).unwrap().name, "PC");
    let seen = pc.node.peers().list().unwrap().remove(0);
    assert_eq!((seen.name.as_str(), seen.platform, seen.mine), ("Celular", Platform::Android, false));
    assert!(pc.screen.codes.lock().unwrap().is_empty(), "o QR não pergunta nada no PC");

    // O mesmo convite não serve para um segundo aparelho.
    let other = Node::open(&dir.0.join("outro"), "Outro", DeviceKind::Phone, Platform::Ios).unwrap();
    assert!(other.pair_with_invite(&invite).is_err());
    assert_eq!(pc.node.peers().list().unwrap().len(), 1);
}

#[test]
fn codigo_e_igual_nos_dois_e_recusar_nao_pareia() {
    let dir = Dir::new("codigo");
    let pc = Pc::start(&dir, Screen::default());
    let phone = phone(&dir);
    pc.open_pairing();
    assert!(matches!(phone.pair_with_code(pc.addr, |_, _| false), Err(Error::Refused(Reason::Declined))));
    // A outra pergunta ainda pode estar fechando.
    std::thread::sleep(Duration::from_millis(200));
    assert!(pc.node.peers().list().unwrap().is_empty() && phone.peers().list().unwrap().is_empty());

    let mut shown = String::new();
    phone
        .pair_with_code(pc.addr, |name, code| {
            assert_eq!(name, "PC");
            shown = code.into();
            true
        })
        .unwrap();
    assert_eq!(pc.screen.codes.lock().unwrap().last(), Some(&shown));
    wait("PC guardar o celular", || pc.node.peers().list().unwrap().len() == 1);

    let dir = Dir::new("codigo-pc-recusa");
    let pc = Pc::start(&dir, Screen { refuse_pairing: true, ..Screen::default() });
    let phone = self::phone(&dir);
    pc.open_pairing();
    assert!(matches!(phone.pair_with_code(pc.addr, |_, _| true), Err(Error::Refused(Reason::Declined))));
    assert!(pc.node.peers().list().unwrap().is_empty() && phone.peers().list().unwrap().is_empty());
}

#[test]
fn conversa_e_arquivos_nos_dois_sentidos_da_mesma_conexao() {
    let dir = Dir::new("fluxo");
    let (pc, phone, session, screen) = paired(&dir, downloads(&dir, "pc-dl"), downloads(&dir, "cel-dl"));
    let pc_dl = dir.0.join("pc-dl");
    fs::write(pc_dl.join("foto.jpg"), b"antiga").unwrap();

    let (big, data) = file(&dir, "foto.jpg", 9_000_000);
    let (empty, _) = file(&dir, "vazio.txt", 0);
    let back = pc.node.session(&phone.id()).unwrap();
    assert!(back.supports("files"));

    // Os dois mandam arquivos grandes ao mesmo tempo, e mensagens no meio.
    std::thread::scope(|s| {
        s.spawn(|| {
            let mut last = (0, 0);
            session.send_files(&[big.clone(), empty], &CancelToken::default(), |d, t| last = (d, t)).unwrap();
            assert_eq!(last, (9_000_000, 9_000_000));
        });
        s.spawn(|| back.send_files(std::slice::from_ref(&big), &CancelToken::default(), |_, _| {}).unwrap());
        let long = "ação ".repeat(30_000);
        session.send_text(&Session::new_text(&long).unwrap()).unwrap();
        back.send_text(&Session::new_text("oi do PC").unwrap()).unwrap();
        assert_eq!(*pc.screen.texts.lock().unwrap(), [format!("Celular: {long}")]);
    });
    assert_eq!(*screen.texts.lock().unwrap(), ["PC: oi do PC"]);
    assert_eq!(fs::read(pc_dl.join("foto.jpg")).unwrap(), b"antiga", "não substitui");
    assert!(fs::read(pc_dl.join("foto (1).jpg")).unwrap() == data);
    assert!(fs::read(dir.0.join("cel-dl/foto.jpg")).unwrap() == data);
    assert_eq!(count(&pc_dl), 3, "sem .parcial sobrando");
    wait("aviso de fim", || pc.screen.finished.lock().unwrap().pop_front() == Some((2, None)));
}

/// O próximo pacote local de controle, já lido.
fn control(local: &UnixStream) -> Control {
    let (kind, body) = screen::read_packet(local).unwrap();
    assert_eq!(kind, screen::CONTROL);
    serde_json::from_slice(&body).unwrap()
}

#[test]
fn tela_so_para_aparelho_da_pessoa_com_toques_e_fim_dos_dois_lados() {
    let dir = Dir::new("tela");
    let show = || Screen { show_screen: true, ..Screen::default() };
    let (pc, phone, session, _) = paired(&dir, show(), Screen::default());
    let ask = |control: bool, cancel: &CancelToken| {
        let (local, window) = UnixStream::pair().unwrap();
        let (session, cancel) = (session.clone(), cancel.clone());
        (window, std::thread::spawn(move || session.view_screen(control, &cancel, &local)))
    };

    // Pareado, mas de outra pessoa: nem pergunta.
    let (_window, result) = ask(true, &CancelToken::default());
    assert!(matches!(result.join().unwrap(), Err(Error::Refused(Reason::NotMine))));
    assert!(pc.screen.screens_ended.lock().unwrap().is_empty());
    pc.node.peers().update(&phone.id(), |p| p.mine = true).unwrap();

    let (window, result) = ask(true, &CancelToken::default());
    assert_eq!(control(&window), Control::Start { control: true });
    let capture = pc.screen.capture.lock().unwrap().take().unwrap();
    screen::write_control(&capture, &Control::Size { width: 1280, height: 720 }).unwrap();
    assert_eq!(control(&window), Control::Size { width: 1280, height: 720 });
    // Uma imagem grande chega inteira, e muitas seguidas não travam.
    let image: Vec<u8> = (0..300_000u32).map(|i| (i % 253) as u8).collect();
    for _ in 0..50 {
        screen::write_packet(&capture, screen::VIDEO_KEY, &image).unwrap();
        assert!(screen::read_packet(&window).unwrap() == (screen::VIDEO_KEY, image.clone()));
    }
    let touch = Input::Touch { phase: Phase::Down, x: 0.25, y: 0.5 };
    screen::write_control(&window, &Control::Input(touch.clone())).unwrap();
    // Um toque fora da tela não passa.
    screen::write_control(&window, &Control::Input(Input::Secondary { x: 7.0, y: 0.0 })).unwrap();
    screen::write_control(&window, &Control::Input(Input::Text { text: "olá".into() })).unwrap();
    let next = || loop {
        match control(&capture) {
            Control::NeedKey => {}
            other => break other,
        }
    };
    assert_eq!(next(), Control::Input(touch));
    assert_eq!(next(), Control::Input(Input::Text { text: "olá".into() }));

    // O controle pode ser desligado e religado no meio.
    for on in [false, true] {
        screen::write_control(&capture, &Control::Start { control: on }).unwrap();
        assert_eq!(control(&window), Control::Start { control: on });
    }

    // Quem mostra encerra: quem vê é avisado.
    drop(capture);
    assert!(result.join().unwrap().is_err());
    wait("fim no PC", || pc.screen.screens_ended.lock().unwrap().len() == 1);

    // Quem vê fecha a janela: a captura termina.
    let (window, result) = ask(false, &CancelToken::default());
    assert_eq!(control(&window), Control::Start { control: false });
    let capture = pc.screen.capture.lock().unwrap().take().unwrap();
    // Quem só pediu para ver não passa a controlar, nem se a captura disser.
    screen::write_control(&capture, &Control::Start { control: true }).unwrap();
    assert_eq!(control(&window), Control::Start { control: false });
    screen::write_control(&window, &Control::Input(Input::Key { key: "home".into() })).unwrap();
    drop(window);
    assert!(result.join().unwrap().is_err());
    while let Ok((_, body)) = screen::read_packet(&capture) {
        assert_eq!(serde_json::from_slice::<Control>(&body).unwrap(), Control::NeedKey);
    }

    // O mesmo com vídeo e toques passando: o fim pode ser notado na escrita, e o
    // outro lado precisa saber do mesmo jeito.
    for viewer_leaves in [true, false].repeat(10) {
        let (window, result) = ask(true, &CancelToken::default());
        assert_eq!(control(&window), Control::Start { control: true });
        let capture = pc.screen.capture.lock().unwrap().take().unwrap();
        let (source, hand) = (capture.try_clone().unwrap(), window.try_clone().unwrap());
        let video = std::thread::spawn(move || while screen::write_packet(&source, screen::VIDEO_KEY, &[7; 20_000]).is_ok() {});
        let drain = capture.try_clone().unwrap();
        let taps = std::thread::spawn(move || while screen::read_packet(&drain).is_ok() {});
        // Mouse rápido: só parte dos movimentos vai para a rede.
        let tap = Control::Input(Input::Touch { phase: Phase::Move, x: 0.5, y: 0.5 });
        let fingers = std::thread::spawn(move || while screen::write_control(&hand, &tap).is_ok() {});
        for _ in 0..20 {
            screen::read_packet(&window).unwrap();
        }
        let leaving = if viewer_leaves { &window } else { &capture };
        leaving.shutdown(std::net::Shutdown::Both).unwrap();
        wait("fim da captura", || video.is_finished() && taps.is_finished());
        wait("fim de quem vê", || result.is_finished());
        window.shutdown(std::net::Shutdown::Both).unwrap();
        wait("fim dos toques", || fingers.is_finished());
    }

    // A conexão continua servindo para o resto.
    session.send_text(&Session::new_text("oi").unwrap()).unwrap();
}

#[test]
fn cancelar_de_qualquer_lado() {
    let dir = Dir::new("cancelar");
    let (pc, _, session, _) = paired(&dir, downloads(&dir, "dl"), Screen::default());
    let (big, _) = file(&dir, "a.bin", 60_000_000);
    let cancel = CancelToken::default();
    let result = session.send_files(std::slice::from_ref(&big), &cancel, |done, _| {
        if done > 10_000_000 {
            cancel.cancel();
        }
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    wait("PC saber do cancelamento", || !pc.screen.finished.lock().unwrap().is_empty());
    assert_eq!(pc.screen.finished.lock().unwrap().pop_front(), Some((0, Some("cancelado".into()))));
    assert_eq!(count(&dir.0.join("dl")), 0, "o incompleto some");
    // A sessão continua boa.
    session.send_text(&Session::new_text("ainda aqui").unwrap()).unwrap();
}

#[test]
fn desistir_enquanto_o_outro_decide() {
    let dir = Dir::new("desistir");
    let screen = Screen { think: Duration::from_millis(600), ..downloads(&dir, "dl") };
    let (pc, _, session, _) = paired(&dir, screen, Screen::default());
    let (path, _) = file(&dir, "a.bin", 10);
    let cancel = CancelToken::default();
    let button = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        button.cancel();
    });
    assert!(matches!(session.send_files(&[path], &cancel, |_, _| {}), Err(Error::Cancelled)));
    wait("fim no PC", || !pc.screen.finished.lock().unwrap().is_empty());
    assert_eq!(count(&dir.0.join("dl")), 0);
}

// ----------------------------------------------------------------- ataques

/// Item 1: a promessa é de quem atende, e o PC mostra todo código que o outro
/// lado consegue calcular. Moer códigos em silêncio não é mais possível.
#[test]
fn invasor_nao_calcula_o_codigo_sem_ele_aparecer_na_tela() {
    let dir = Dir::new("moagem");
    let pc = Pc::start(&dir, Screen::default());
    pc.open_pairing();
    let id = Identity::generate().unwrap();

    // Sai antes de mandar o seu número: só viu uma promessa.
    for _ in 0..20 {
        let (mut c, _) = pc.raw(&id, Intent::Pair);
        c.send(&Message::PairCode).unwrap();
        assert!(matches!(c.recv(soon()).unwrap(), Message::PairCommit { .. }));
    }
    assert!(pc.screen.codes.lock().unwrap().is_empty());

    // Cada número revelado custa um código na tela, e são 3 por vez.
    let (mut revealed, mut refused) = (0, 0);
    for _ in 0..10 {
        let (mut c, _) = pc.raw(&id, Intent::Pair);
        if c.send(&Message::PairCode).is_err() {
            continue;
        }
        let Ok(Message::PairCommit { .. }) = c.recv(soon()) else {
            refused += 1;
            continue;
        };
        c.send(&Message::PairNonce { nonce: [1; 32] }).unwrap();
        match c.recv(soon()) {
            Ok(Message::PairReveal { .. }) => revealed += 1,
            _ => refused += 1,
        }
        drop(c);
        // Dá tempo de a pergunta anterior fechar.
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!((revealed, refused), (3, 7));
    assert_eq!(pc.screen.codes.lock().unwrap().len(), 3);
    assert!(pc.node.peers().list().unwrap().is_empty());
}

#[test]
fn numero_diferente_do_prometido_e_recusado() {
    let dir = Dir::new("promessa");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let id = Identity::generate().unwrap();
        let mut c = Channel::accept(listener.accept().unwrap().0, &id, soon()).unwrap();
        c.recv::<Message>(soon()).unwrap();
        c.send(&Message::Welcome { paired: false, about: About::default() }).unwrap();
        c.recv::<Message>(soon()).unwrap();
        c.send(&Message::PairCommit { hash: [7; 32] }).unwrap();
        c.recv::<Message>(soon()).unwrap();
        c.send(&Message::PairReveal { nonce: [9; 32] }).unwrap();
        std::thread::sleep(Duration::from_secs(1));
    });
    let result = phone(&dir).pair_with_code(addr, |_, _| panic!("não pode chegar a mostrar o código"));
    assert!(matches!(result, Err(Error::Protocol(_))));
}

#[test]
fn desconhecido_nao_faz_nada_fora_do_modo_de_parear() {
    let dir = Dir::new("desconhecido");
    let pc = Pc::start(&dir, Screen::default());
    let id = Identity::generate().unwrap();

    let (mut c, welcome) = pc.raw(&id, Intent::Pair);
    assert_eq!(welcome, Message::Welcome { paired: false, about: About::default() }, "nem o nome");
    assert_eq!(c.recv::<Message>(soon()).unwrap(), Message::Refuse { reason: Reason::NotPairing });

    // Ignora a resposta e insiste.
    let (mut c, _) = pc.raw(&id, Intent::Session);
    let _ = c.send(&Message::Text(Session::new_text("invasor").unwrap()));
    assert!(c.recv::<Message>(soon()).is_err());

    pc.open_pairing();
    pc.node.close_pairing();
    let (mut c, _) = pc.raw(&id, Intent::Pair);
    assert_eq!(c.recv::<Message>(soon()).unwrap(), Message::Refuse { reason: Reason::NotPairing });
    assert!(pc.screen.texts.lock().unwrap().is_empty() && pc.screen.codes.lock().unwrap().is_empty());
}

/// Itens 2 e 3: mensagem enorme, gotejamento e conexões caladas.
#[test]
fn desconhecido_nao_gasta_memoria_nem_segura_as_vagas() {
    let dir = Dir::new("vagas");
    let (pc, phone, session, screen) = paired(&dir, Screen::default(), Screen::default());

    let id = Identity::generate().unwrap();
    let mut c = Channel::connect(TcpStream::connect(pc.addr).unwrap(), &id, soon()).unwrap();
    let _ = c.send(&serde_json::json!({ "t": "hello", "lixo": "x".repeat(5000) }));
    assert!(c.recv::<Message>(soon()).is_err(), "passa de 4 KB");

    // Muitas conexões gotejando: a sessão aberta segue, e as vagas voltam em
    // 10 s mesmo com bytes chegando.
    let mut slow: Vec<_> = (0..20).map(|_| TcpStream::connect(pc.addr).unwrap()).collect();
    session.send_text(&Session::new_text("passa").unwrap()).unwrap();
    session.close();
    let start = Instant::now();
    let handler = screen as Arc<dyn Handler>;
    let pc_id = pc.node.id();
    loop {
        for s in &mut slow {
            let _ = s.write_all(&[0]);
        }
        if phone.connect(pc.addr, &pc_id, &handler).is_ok() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(14), "vagas presas");
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Item 4: remover corta a sessão aberta, mesmo pelo arquivo (outro processo).
#[test]
fn remover_derruba_a_sessao_aberta() {
    let dir = Dir::new("remover");
    let (pc, phone, session, screen) = paired(&dir, Screen::default(), Screen::default());
    assert!(pc.node.forget(&phone.id()).unwrap());
    wait("celular saber", || screen.forgotten.load(Ordering::SeqCst) && session.is_closed());
    assert!(phone.peers().list().unwrap().is_empty());

    let dir = Dir::new("remover-arquivo");
    let (pc, phone, session, _) = paired(&dir, Screen::default(), Screen::default());
    pc.node.peers().remove(&phone.id()).unwrap();
    assert!(session.send_text(&Session::new_text("ainda dentro?").unwrap()).is_err());
    assert!(pc.screen.texts.lock().unwrap().is_empty());

    // Sessão parada também cai, em poucos segundos.
    let dir = Dir::new("remover-parada");
    let (pc, phone, session, _) = paired(&dir, Screen::default(), Screen::default());
    pc.node.peers().remove(&phone.id()).unwrap();
    wait("sessão parada cair", || session.is_closed());
}

/// Itens 6 e 7: a interface vê o nome que será gravado, e ofertas absurdas são
/// recusadas antes de perguntar.
#[test]
fn oferta_enganosa_ou_absurda() {
    let dir = Dir::new("oferta");
    let (pc, _, session, _) = paired(&dir, downloads(&dir, "dl"), Screen::default());
    drop(session);
    let id = Identity::generate().unwrap();
    pc.node.peers().add(Peer { key: *id.public(), ..pc.node.peers().list().unwrap().remove(0) }).unwrap();
    let info = |name: &str, size| FileInfo { name: name.into(), size };

    for (files, expected) in [
        (vec![info("a", u64::MAX), info("b", 1)], Reason::TooMuch),
        (vec![info("a", 0); 1001], Reason::TooMuch),
        (vec![], Reason::TooMuch),
        (vec![info("Contrato.pdf\n\n/foto\u{202e}gpj.desktop", u64::MAX / 2)], Reason::NoSpace),
    ] {
        let reply = raw_request(&pc, &id, &Message::Offer { files }, &[]);
        assert_eq!(reply, Some(Message::Refuse { reason: expected }));
    }
    assert_eq!(*pc.screen.offered.lock().unwrap(), ["fotogpj.desktop"]);

    // Mais dados que o anunciado.
    let offer = Message::Offer { files: vec![info("a.bin", 100)] };
    assert_eq!(raw_request(&pc, &id, &offer, &[0; 101]), Some(Message::Refuse { reason: Reason::Other }));
    assert_eq!(count(&dir.0.join("dl")), 0);
}

/// Faz um pedido cru pela API pública de testes do canal: manda a mensagem no
/// pedido 1 e, se houver `data`, os dados depois do aceite. Devolve a última
/// resposta.
fn raw_request(pc: &Pc, id: &Identity, message: &Message, data: &[u8]) -> Option<Message> {
    let (mut c, _) = pc.raw(id, Intent::Session);
    c.send_request(1, message).unwrap();
    let reply = c.recv(soon()).ok()?;
    if data.is_empty() || reply != Message::Accept {
        return Some(reply);
    }
    c.send_request_data(1, data).unwrap();
    c.recv(soon()).ok()
}

/// Item 8: uma falha da interface não impede o próximo pareamento.
#[test]
fn falha_da_interface_nao_trava_o_pareamento() {
    let dir = Dir::new("falha");
    let pc = Pc::start(&dir, Screen { crash: AtomicBool::new(true), ..Screen::default() });
    let phone = phone(&dir);
    pc.open_pairing();
    assert!(phone.pair_with_code(pc.addr, |_, _| true).is_err());
    phone.pair_with_code(pc.addr, |_, _| true).unwrap();
}

#[test]
fn dados_gravados_so_o_dono_le_e_a_chave_nao_muda_sozinha() {
    let dir = Dir::new("identidade");
    let data = dir.0.join("dados");
    // Dois processos no primeiro uso chegam à mesma chave.
    let ids: Vec<_> = std::thread::scope(|s| {
        let all: Vec<_> = (0..8).map(|_| s.spawn(|| Identity::load_or_create(&data).unwrap().id())).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(ids.iter().all(|i| *i == ids[0]));

    let node = Node::open(&data, "PC", DeviceKind::Desktop, Platform::Kalangos).unwrap();
    let key = *Identity::generate().unwrap().public();
    node.peers()
        .add(Peer {
            name: "x".into(),
            kind: DeviceKind::Phone,
            platform: Platform::Ios,
            key,
            mine: true,
            paired_at: 0,
            seen_at: 0,
            address: None,
        })
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(data.clone()), 0o700);
        assert_eq!(mode(data.join("chave")), 0o600);
        assert_eq!(mode(data.join("pareados.json")), 0o600);
    }
    fs::write(data.join("chave"), b"curto").unwrap();
    assert!(Identity::load_or_create(&data).is_err());
}

// ------------------------------------------------------- segunda revisão

/// N1: `forget` no instante em que o aparelho conecta não deixa sessão viva.
#[test]
fn removido_enquanto_conecta_nao_fica_com_sessao() {
    let dir = Dir::new("n1");
    let pc = Pc::start(&dir, Screen::default());
    let phone = phone(&dir);
    let handler = Arc::new(Screen::default()) as Arc<dyn Handler>;
    for round in 0..40 {
        phone.pair_with_invite(&pc.open_pairing()).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| phone.connect(pc.addr, &pc.node.id(), &handler));
            std::thread::sleep(Duration::from_micros(150 * round));
            pc.node.forget(&phone.id()).unwrap();
            // Quem já voltou do forget não pode achar sessão que aceite envio.
            if let Some(session) = pc.node.session(&phone.id()) {
                std::thread::sleep(Duration::from_millis(50));
                assert!(session.is_closed() || session.send_text(&Session::new_text("x").unwrap()).is_err());
            }
        });
    }
}

/// N2: a queda fecha as perguntas, e cair e voltar não acumula ofertas.
#[test]
fn queda_fecha_as_perguntas() {
    let dir = Dir::new("n2");
    let (pc, _, session, _) =
        paired(&dir, Screen { think: Duration::from_secs(60), ..Screen::default() }, Screen::default());
    session.close();
    let id = Identity::generate().unwrap();
    pc.node.peers().add(Peer { key: *id.public(), ..pc.node.peers().list().unwrap().remove(0) }).unwrap();
    for _ in 0..5 {
        let (mut c, _) = pc.raw(&id, Intent::Session);
        for n in 0..6 {
            let files = vec![FileInfo { name: "a".into(), size: 1 }];
            c.send_request(2 * n + 1, &Message::Offer { files }).unwrap();
        }
        wait("4 perguntas", || pc.screen.asking.load(Ordering::SeqCst) == 4);
        drop(c);
        wait("perguntas fechadas", || pc.screen.asking.load(Ordering::SeqCst) == 0);
    }
}

/// N3: vagas cheias por outros endereços não impedem ninguém de conectar.
#[cfg(target_os = "linux")] // Só o Linux atende em 127.0.0.0/8 inteiro.
#[test]
fn vagas_cheias_dao_lugar_a_quem_chega() {
    let dir = Dir::new("n3");
    let (pc, phone, session, screen) = paired(&dir, Screen::default(), Screen::default());
    session.close();
    let mut held = Vec::new();
    for ip in 2..8u8 {
        for _ in 0..4 {
            let any = std::net::Ipv4Addr::new(127, 0, 0, ip);
            // O endereço de origem é escolhido ligando a partir de um socket
            // que já o ocupa.
            held.push(connect_from(any, pc.addr));
        }
    }
    let handler = screen as Arc<dyn Handler>;
    for _ in 0..10 {
        phone.connect(pc.addr, &pc.node.id(), &handler).unwrap().close();
    }
}

#[cfg(target_os = "linux")]
fn connect_from(ip: std::net::Ipv4Addr, to: SocketAddr) -> TcpStream {
    use rustix::net::{bind, connect, socket, AddressFamily, SocketType};
    let fd = socket(AddressFamily::INET, SocketType::STREAM, None).unwrap();
    bind(&fd, &SocketAddr::new(ip.into(), 0)).unwrap();
    connect(&fd, &to).unwrap();
    fd.into()
}

/// N4: uma falha da interface encerra a sessão, em vez de deixá-la sem controle.
#[test]
fn falha_da_interface_encerra_a_sessao() {
    let dir = Dir::new("n4");
    let (pc, phone, session, _) =
        paired(&dir, Screen { crash_on_text: true, ..Screen::default() }, Screen::default());
    assert!(session.send_text(&Session::new_text("x").unwrap()).is_err());
    wait("sessão encerrada", || pc.node.session(&phone.id()).is_none() && session.is_closed());
}

/// N5: trocar o QR não devolve códigos, e fechar a página vale até para a
/// pergunta que já está na tela.
#[test]
fn janela_de_parear_vale_para_um_e_enquanto_aberta() {
    let dir = Dir::new("n5");
    let pc = Pc::start(&dir, Screen { refuse_pairing: true, ..Screen::default() });
    let phone = phone(&dir);
    pc.open_pairing();
    for _ in 0..3 {
        assert!(phone.pair_with_code(pc.addr, |_, _| true).is_err());
        assert!(pc.node.renew_secret().unwrap().is_some());
        std::thread::sleep(Duration::from_millis(50));
    }
    let blocked = phone.pair_with_code(pc.addr, |_, _| panic!("quarto código"));
    assert!(matches!(blocked, Err(Error::Refused(Reason::NotPairing))));

    let dir = Dir::new("n5-fechada");
    let pc = Pc::start(&dir, Screen::default());
    let phone = self::phone(&dir);
    pc.open_pairing();
    let result = phone.pair_with_code(pc.addr, |_, _| {
        wait("código no PC", || !pc.screen.codes.lock().unwrap().is_empty());
        std::thread::sleep(Duration::from_millis(50));
        pc.node.close_pairing();
        true
    });
    // O PC já tinha dito sim; ao fechar a página, não guarda o aparelho.
    let _ = result;
    std::thread::sleep(Duration::from_millis(100));
    assert!(pc.node.peers().list().unwrap().is_empty());
    assert!(pc.node.renew_secret().unwrap().is_none());
}

/// N7: confirmação vazia não renova o prazo.
#[test]
fn confirmacao_vazia_encerra_o_envio() {
    let dir = Dir::new("n7");
    let (pc, _, session, _) = paired(&dir, Screen::default(), Screen::default());
    session.close();
    let id = Identity::generate().unwrap();
    let peer = Peer { key: *id.public(), ..pc.node.peers().list().unwrap().remove(0) };
    pc.node.peers().add(peer.clone()).unwrap();
    let (mut c, _) = pc.raw(&id, Intent::Session);
    wait("sessão", || pc.node.session(&peer.id()).is_some());
    let back = pc.node.session(&peer.id()).unwrap();
    let (big, _) = file(&dir, "a.bin", 60_000_000);
    let sending = std::thread::spawn(move || back.send_files(&[big], &CancelToken::default(), |_, _| {}));
    assert!(matches!(c.recv::<Message>(soon()).unwrap(), Message::Offer { .. }));
    c.send_request(2, &Message::Accept).unwrap();
    c.send_request(2, &Message::Ack { frames: 0 }).unwrap();
    assert!(matches!(sending.join().unwrap(), Err(Error::Protocol(_))));
}

/// O Android suspende o app sem fechar a conexão.
#[test]
fn celular_suspenso_nao_passa_por_conectado() {
    let dir = Dir::new("suspenso");
    let (pc, phone, session, _) = paired(&dir, Screen::default(), Screen::default());
    let id = phone.id();
    assert!(session.is_alive());
    assert!(pc.node.live_session(&id).is_some());

    // Conexão mais nova, que não responde a nada: sai, e fica a que responde.
    let identity = Identity::load_or_create(&dir.0.join("celular")).unwrap();
    let (_mute, _) = pc.raw(&identity, Intent::Session);
    wait("a muda é a mais nova", || pc.node.session(&id).is_some_and(|s| !s.is_alive()));
    assert!(pc.node.live_session(&id).unwrap().is_alive());

    phone.close_sessions();
    assert!(session.is_closed());
    wait("o PC soube", || pc.node.session(&id).is_none());
    assert!(pc.node.live_session(&id).is_none());
}
