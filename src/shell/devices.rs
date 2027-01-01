//! Dispositivos: a ligação com celulares e outros computadores
//! (Configurações → Dispositivos; protocolo na biblioteca `link/`).
//!
//! O processo `kalango-shell --dispositivos` atende os aparelhos pareados:
//! guarda as conexões, recebe arquivos e mensagens, envia os da fila e avisa
//! pelas notificações. Quem o abre:
//! - a área de trabalho ao entrar, só se há aparelho pareado: quem não usa
//!   não tem porta aberta;
//! - a página das Configurações e o "Enviar para um aparelho" do Thunar.
//!
//! As janelas falam com ele pelo socket `$XDG_RUNTIME_DIR/kalango-dispositivos.sock`
//! (um pedido JSON por conexão, uma linha de resposta). **Só aceita parear
//! enquanto a página de conectar está aberta:** ela pede o estado a cada
//! segundo e, sem pedido por [`PAGE_TIMEOUT`], o serviço deixa de aceitar.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpListener};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use kalango_link::message::{DeviceKind, Platform, Reason, Text};
use kalango_link::node::{Handler, Node};
use kalango_link::peers::Peer;
use kalango_link::screen::{self, Ask, Grant};
use kalango_link::session::{CancelToken, Session};
use kalango_link::transfer::Incoming;
use kalango_link::{names, Error, SERVICE};
use serde_json::{json, Value};

use crate::common::i18n::tr;
use crate::shell::{remote, session};

/// Argumento do processo do serviço.
pub const SERVICE_ARG: &str = "--dispositivos";
/// "Enviar para um aparelho" (Thunar): `kalango-shell --enviar ARQUIVOS...`.
pub const SEND_ARG: &str = "--enviar";

/// Super+Esc: ninguém mais vê esta tela.
pub const STOP_ARG: &str = "--parar-tela";

/// Portas tentadas, em ordem (as do `kalango-firewall dispositivos`).
const PORTS: std::ops::RangeInclusive<u16> = 28740..=28747;
/// A página de conectar fechou se passou este tempo sem pedir o estado.
const PAGE_TIMEOUT: Duration = Duration::from_secs(4);
/// Por quanto tempo a página de conectar aceita aparelhos.
const PAIRING: Duration = Duration::from_secs(600);
/// Quanto esperar a pessoa responder a uma pergunta.
const ANSWER: Duration = Duration::from_secs(120);
/// Quanto esperar a resposta a um pedido para ver esta tela.
const SCREEN_ANSWER: Duration = Duration::from_secs(60);
/// Quanto um envio espera o aparelho aparecer.
const QUEUE_LIMIT: Duration = Duration::from_secs(24 * 3600);
/// Mensagens guardadas por aparelho (só na memória: somem ao sair da sessão).
const MAX_MESSAGES: usize = 200;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ------------------------------------------------------------- arquivos

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from)
}

/// Chave deste computador e aparelhos pareados (`$KALANGO_LINK_DIR` nos testes).
fn data_dir() -> PathBuf {
    std::env::var_os("KALANGO_LINK_DIR").map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map_or_else(|| home().join(".local/share"), PathBuf::from)
            .join("kalango/dispositivos")
    })
}

fn conf_file() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map_or_else(|| home().join(".config"), PathBuf::from)
        .join("kalango/dispositivos.conf")
}

/// A pessoa não desligou os Dispositivos.
pub fn enabled() -> bool {
    !fs::read_to_string(conf_file()).is_ok_and(|t| t.lines().any(|l| l.trim() == "ligado=nao"))
}

/// Grava a escolha; desligar também encerra o serviço.
pub fn set_enabled(on: bool) -> std::io::Result<()> {
    let path = conf_file();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, format!("ligado={}\n", if on { "sim" } else { "nao" }))?;
    if !on {
        let _ = request(&json!({ "op": "quit" }));
    }
    Ok(())
}

fn socket_path() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("kalango-dispositivos.sock"))
}

/// Nome do computador mostrado nos aparelhos.
pub fn computer_name() -> String {
    fs::read_to_string("/proc/sys/kernel/hostname").map_or_else(|_| "KalangOS".into(), |s| s.trim().into())
}

// -------------------------------------------------------------- cliente

/// Faz um pedido ao serviço; `None` se ele não está rodando.
pub fn request(body: &Value) -> Option<Value> {
    let mut stream = UnixStream::connect(socket_path()?).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    writeln!(stream, "{body}").ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// Pede a tela de um aparelho; a conexão fica com quem mostra
/// ([`crate::shell::screen_view`]). `None` sem o serviço.
pub fn open_screen(device: &str) -> Option<UnixStream> {
    if !(enabled() && ensure_service()) {
        return None;
    }
    let mut stream = UnixStream::connect(socket_path()?).ok()?;
    stream.write_all(crate::shell::screen_view::request_line(device).as_bytes()).ok()?;
    Some(stream)
}

/// Super+Esc: encerra para quem estiver vendo esta tela.
pub fn stop_screen() {
    request(&json!({ "op": "stop-screen" }));
}

/// Abre o serviço se ele não está rodando; `false` se não respondeu.
pub fn ensure_service() -> bool {
    let ping = json!({ "op": "ping" });
    if request(&ping).is_some() {
        return true;
    }
    spawn();
    (0..30).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        request(&ping).is_some()
    })
}

fn spawn() {
    use std::os::unix::process::CommandExt;
    let _ = Command::new(session::own_exe())
        .arg(SERVICE_ARG)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|mut child| std::thread::spawn(move || child.wait()));
}

/// Área de trabalho, ao abrir: abre o serviço se há com quem falar. Um que já
/// rodava sai antes: depois de uma atualização ele ainda seria o antigo.
pub fn start() {
    let paired = kalango_link::peers::Peers::new(&data_dir()).list().is_ok_and(|l| !l.is_empty());
    if enabled() && paired {
        std::thread::spawn(|| {
            if request(&json!({ "op": "quit" })).is_some() {
                std::thread::sleep(Duration::from_millis(500));
            }
            spawn();
        });
    }
}

/// Script que só libera ou fecha as portas dos dispositivos.
const FIREWALL_HELPER: &str = "/usr/local/sbin/kalango-firewall-dispositivos";

/// Abre (ou fecha) a porta no firewall, só para a rede local. Não pede senha:
/// o `kalango-firewall-dispositivos` (política própria no polkit) só sabe
/// mexer nesta regra.
pub fn open_firewall(on: bool) -> bool {
    use crate::settings::firewall;
    if !firewall::available() || !firewall::read().is_some_and(|c| c.enabled) {
        return true;
    }
    Command::new("pkexec")
        .args([FIREWALL_HELPER, if on { "ligar" } else { "desligar" }])
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// O firewall está ligado e nenhuma regra ativa libera a porta.
pub fn port_blocked() -> bool {
    crate::settings::firewall::read().is_some_and(|c| {
        c.enabled && !c.rules.iter().any(|r| r.enabled && r.proto == "tcp" && (r.first..=r.last).contains(PORTS.start()))
    })
}

/// `kalango-shell --enviar ARQUIVOS...`: com um aparelho envia direto; com
/// mais, pergunta qual.
pub fn send_cli(files: &[String]) {
    let warn = |text: &str| {
        let _ = Command::new("zenity").args(["--info", "--no-markup", "--title", tr("Devices", "Dispositivos"), "--text", text]).status();
    };
    let paths: Vec<PathBuf> = files.iter().filter_map(|f| fs::canonicalize(f).ok()).collect();
    if paths.is_empty() || paths.iter().any(|p| !p.is_file()) {
        return warn(tr(
            "Folders can't be sent yet. Compress the folder and send the file.",
            "Ainda não dá para enviar pastas. Compacte a pasta e envie o arquivo.",
        ));
    }
    let state = if enabled() && ensure_service() { request(&json!({ "op": "state" })) } else { None };
    let devices = state.as_ref().and_then(|s| s["devices"].as_array()).cloned().unwrap_or_default();
    let device = match devices.as_slice() {
        [] => {
            // Leva à página de conectar.
            session::open("settings:16");
            return;
        }
        [one] => one["id"].as_str().map(str::to_owned),
        many => choose(many),
    };
    if let Some(id) = device {
        request(&json!({ "op": "send", "device": id, "paths": paths }));
    }
}

fn choose(devices: &[Value]) -> Option<String> {
    let mut cmd = Command::new("zenity");
    cmd.args(["--list", "--hide-header", "--hide-column=1", "--print-column=1", "--column=id", "--column=nome"])
        .args(["--title", tr("Send to", "Enviar para")])
        .args(["--text", tr("Send to", "Enviar para")]);
    for d in devices {
        cmd.arg(d["id"].as_str()?).arg(d["name"].as_str()?);
    }
    let out = cmd.output().ok()?;
    let id = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!id.is_empty()).then_some(id)
}

// -------------------------------------------------------------- serviço

/// O que está para ser enviado a um aparelho.
struct Job {
    number: u64,
    peer: String,
    what: Payload,
    since: Instant,
    cancel: CancelToken,
    done: u64,
    total: u64,
}

#[derive(Clone)]
enum Payload {
    Files(Vec<PathBuf>),
    Text(Text),
}

struct ChatMessage {
    id: String,
    outgoing: bool,
    body: String,
    time: u64,
}

/// Número a comparar, esperando a pessoa.
struct Question {
    name: String,
    code: String,
    answer: Sender<bool>,
}

/// O que fazer quando a pessoa clica num botão da notificação.
enum OnAction {
    Offer(Sender<bool>),
    Open(PathBuf),
    OpenFolder(PathBuf),
    Link(String),
    Copy(String),
    /// Ver a tela: `Some(true)` deixa também controlar.
    Screen(Sender<Option<bool>>),
    /// Parar de mostrar a tela (o botão ou fechar o aviso).
    Stop(CancelToken),
}

/// Quem está vendo (ou pediu para ver) esta tela.
struct Sharing {
    ask: String,
    cancel: CancelToken,
    notice: Option<u32>,
}

#[derive(Default)]
struct State {
    /// Último pedido da página de conectar, e até quando aceita aparelhos.
    page_seen: Option<Instant>,
    pairing_until: Option<Instant>,
    question: Option<Question>,
    /// Aparelho que acabou de parear ("de quem é?").
    just_paired: Option<String>,
    jobs: VecDeque<Job>,
    /// Aparelhos com uma thread enviando.
    sending: HashSet<String>,
    chats: HashMap<String, Vec<ChatMessage>>,
    counter: u64,
}

struct App {
    node: Node,
    port: u16,
    downloads: PathBuf,
}

static APP: OnceLock<App> = OnceLock::new();
static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);
static ANNOUNCED: Mutex<Option<(String, Child)>> = Mutex::new(None);
static SHARING: Mutex<Option<Sharing>> = Mutex::new(None);
/// Aparelhos com a janela da tela aberta neste computador.
static VIEWING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);
type Actions = HashMap<u32, Vec<(String, OnAction)>>;
static ACTIONS: LazyLock<Mutex<Actions>> = LazyLock::new(Mutex::default);

/// Roda o serviço até a sessão acabar ou os Dispositivos serem desligados.
pub fn run() {
    if let Err(err) = serve() {
        eprintln!("kalango-shell: dispositivos: {err}");
    }
}

fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let path = socket_path().ok_or("sem XDG_RUNTIME_DIR")?;
    // Uma instância: a trava fica aberta enquanto o processo vive.
    let guard = fs::File::create(path.with_extension("lock"))?;
    if guard.try_lock().is_err() {
        return Ok(());
    }
    let node = Node::open(&data_dir(), &computer_name(), DeviceKind::Desktop, Platform::Kalangos)?;
    let listener = listen()?;
    let port = listener.local_addr()?.port();
    let downloads = PathBuf::from(session::xdg_dir(
        &home().to_string_lossy(),
        "XDG_DOWNLOAD_DIR",
        tr("Downloads", "Downloads"),
    ));
    let _ = APP.set(App { node: node.clone(), port, downloads });
    announce(&node.id());
    let _ = std::thread::Builder::new().name("firewall".into()).spawn(|| open_firewall(true));

    let handler: Arc<dyn Handler> = Arc::new(Events);
    std::thread::Builder::new().name("aparelhos".into()).spawn(move || node.serve(&listener, &handler))?;
    std::thread::Builder::new().name("relogio".into()).spawn(tick)?;
    std::thread::Builder::new().name("botoes".into()).spawn(watch_actions)?;

    let _ = fs::remove_file(&path);
    let control = UnixListener::bind(&path)?;
    for stream in control.incoming().flatten() {
        let _ = std::thread::Builder::new().name("pedido".into()).spawn(move || answer(stream));
    }
    drop(guard);
    Ok(())
}

fn listen() -> std::io::Result<TcpListener> {
    let ports: Vec<u16> = match std::env::var("KALANGO_LINK_PORTA").ok().and_then(|p| p.parse().ok()) {
        Some(port) => vec![port],
        None => PORTS.collect(),
    };
    let mut result = Err(std::io::ErrorKind::AddrInUse.into());
    for port in ports {
        // [::] também atende IPv4, exceto com o IPv6 desligado no sistema.
        result = TcpListener::bind(("::", port)).or_else(|_| TcpListener::bind(("0.0.0.0", port)));
        if result.is_ok() {
            break;
        }
    }
    result
}

/// Roda o avahi-publish enquanto a entrada estiver aberta: se este serviço
/// cair, ela fecha e o anúncio sai da rede junto.
const PUBLISH: &str = r#"exec 3<&0
avahi-publish "$@" 3<&- & p=$!
{ read -r _ <&3; kill $p; } & w=$!
wait $p
kill $w"#;

/// Anuncia na rede (Avahi). O nome do computador só aparece enquanto ele
/// aceita parear; no resto do tempo vai o identificador.
fn announce(name: &str) {
    let Some(app) = APP.get() else { return };
    let mut current = lock(&ANNOUNCED);
    if let Some((old, child)) = current.as_mut() {
        // Continua valendo, a não ser que o avahi-publish tenha caído.
        if old == name && matches!(child.try_wait(), Ok(None)) {
            return;
        }
        // O wait fecha a entrada, e o script encerra o avahi-publish.
        let _ = child.wait();
    }
    *current = Command::new("sh")
        .args(["-c", PUBLISH, "sh", "-s", "--", name, SERVICE, &app.port.to_string(), &format!("id={}", app.node.id())])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|child| (name.to_string(), child))
        .ok();
}

/// A cada segundo: fecha o pareamento sem página, vence a fila, refaz o
/// anúncio que caiu e sai se a sessão acabou.
fn tick() {
    let Some(app) = APP.get() else { return };
    let labwc = std::env::var("LABWC_PID").ok();
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if labwc.as_ref().is_some_and(|pid| !Path::new("/proc").join(pid).exists()) {
            quit();
        }
        let mut state = lock(&STATE);
        let page_open = state.page_seen.is_some_and(|t| t.elapsed() < PAGE_TIMEOUT);
        let pairing = page_open && state.pairing_until.is_some_and(|t| Instant::now() < t);
        if !pairing && state.pairing_until.is_some() {
            stop_pairing(&mut state, app);
        }
        if !page_open {
            state.just_paired = None;
        }
        let (old, jobs) = std::mem::take(&mut state.jobs).into_iter().partition::<VecDeque<_>, _>(|j| j.since.elapsed() > QUEUE_LIMIT);
        state.jobs = jobs;
        drop(state);
        for job in old {
            failed(&job.peer, tr("did not connect in 24 hours. The files were not sent.", "não se conectou em 24 horas. Os arquivos não foram enviados."));
        }
        announce(&if pairing { computer_name() } else { app.node.id() });
    }
}

fn stop_pairing(state: &mut State, app: &App) {
    app.node.close_pairing();
    state.pairing_until = None;
    if let Some(q) = state.question.take() {
        let _ = q.answer.send(false);
    }
}

fn quit() -> ! {
    if let Some((_, mut child)) = lock(&ANNOUNCED).take() {
        let _ = child.wait();
    }
    if let Some(path) = socket_path() {
        let _ = fs::remove_file(path);
    }
    std::process::exit(0)
}

// --------------------------------------------------- pedidos das janelas

fn answer(stream: UnixStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    let Ok(reader) = stream.try_clone() else { return };
    if BufReader::new(reader.take(1 << 20)).read_line(&mut line).is_err() {
        return;
    }
    let Ok(body) = serde_json::from_str::<Value>(&line) else { return };
    if body["op"] == "screen" {
        return view_screen(&stream, body["device"].as_str().unwrap_or_default());
    }
    let reply = handle(&body).unwrap_or_else(|e| json!({ "error": e.to_string() }));
    let mut stream = stream;
    let _ = writeln!(stream, "{reply}");
    if body["op"] == "quit" {
        quit();
    }
}

fn handle(body: &Value) -> kalango_link::Result<Value> {
    let Some(app) = APP.get() else { return Ok(Value::Null) };
    let device = body["device"].as_str().unwrap_or_default();
    match body["op"].as_str().unwrap_or_default() {
        // A página de conectar está na tela (renovado a cada segundo).
        "state" => {
            if let Some(pairing) = body["pairing"].as_bool() {
                // Quem controla esta tela não pode parear outro aparelho.
                page(app, pairing && lock(&SHARING).is_none())?;
            }
            return state_json(app);
        }
        "answer" => {
            if let Some(q) = lock(&STATE).question.take() {
                let _ = q.answer.send(body["yes"] == true);
            }
        }
        "stop-screen" => {
            if let Some(sharing) = lock(&SHARING).as_ref() {
                sharing.cancel.cancel();
            }
        }
        // Nem mudar de quem é cada um.
        "mine" if lock(&SHARING).is_some() => {}
        "mine" => {
            app.node.peers().update(device, |p| p.mine = body["mine"] == true)?;
            lock(&STATE).just_paired = None;
        }
        "forget" => {
            app.node.forget(device)?;
            forget_local(device);
        }
        "send" => {
            let paths: Vec<PathBuf> = serde_json::from_value(body["paths"].clone()).unwrap_or_default();
            if !paths.is_empty() {
                enqueue(device, Payload::Files(paths));
            }
        }
        "text" => {
            let text = body["body"].as_str().unwrap_or_default().trim();
            if !text.is_empty() {
                let text = Session::new_text(text)?;
                remember(device, &text, true);
                enqueue(device, Payload::Text(text));
            }
        }
        "cancel" => {
            let mut state = lock(&STATE);
            let number = body["job"].as_u64();
            if let Some(job) = state.jobs.iter().find(|j| Some(j.number) == number) {
                job.cancel.cancel();
            }
            // O que já está sendo enviado sai da lista quando a thread terminar.
            let State { jobs, .. } = &mut *state;
            jobs.retain(|j| Some(j.number) != number || j.done > 0);
        }
        _ => {}
    }
    Ok(json!({ "ok": true }))
}

/// Abre, mantém ou fecha o pareamento conforme o que a página mostra.
fn page(app: &App, pairing: bool) -> kalango_link::Result<()> {
    let mut state = lock(&STATE);
    state.page_seen = Some(Instant::now());
    // Pareou e a pessoa ainda não disse de quem é: a página pode estar pedindo
    // com o estado antigo, e atender reabriria o pareamento à toa.
    let pairing = pairing && state.just_paired.is_none();
    if pairing && state.pairing_until.is_none() {
        app.node.open_pairing(PAIRING, Vec::<IpAddr>::new(), app.port, "")?;
        state.pairing_until = Some(Instant::now() + PAIRING);
        drop(state);
        announce(&computer_name());
    } else if !pairing && state.pairing_until.is_some() {
        stop_pairing(&mut state, app);
    }
    Ok(())
}

fn state_json(app: &App) -> kalango_link::Result<Value> {
    let peers = app.node.peers().list()?;
    let state = lock(&STATE);
    let devices: Vec<Value> = peers
        .iter()
        .map(|p| {
            let id = p.id();
            let jobs: Vec<Value> = state
                .jobs
                .iter()
                .filter(|j| j.peer == id)
                .filter_map(|j| match &j.what {
                    Payload::Files(paths) => Some(json!({
                        "job": j.number, "name": files_label(paths), "done": j.done, "total": j.total,
                    })),
                    Payload::Text(_) => None,
                })
                .collect();
            let messages: Vec<Value> = state
                .chats
                .get(&id)
                .into_iter()
                .flatten()
                .map(|m| json!({ "out": m.outgoing, "body": m.body, "time": m.time }))
                .collect();
            json!({
                "id": id, "name": p.name, "mine": p.mine, "paired": p.paired_at,
                "phone": is_phone(p),
                "connected": app.node.session(&id).is_some(),
                "screen": app.node.session(&id).is_some_and(|s| s.supports("screen")),
                "jobs": jobs, "messages": messages,
            })
        })
        .collect();
    Ok(json!({
        "devices": devices,
        "pairing": state.pairing_until.is_some(),
        "question": state.question.as_ref().map(|q| json!({ "name": q.name, "code": q.code })),
        "justPaired": state.just_paired,
    }))
}

fn is_phone(peer: &Peer) -> bool {
    matches!(peer.kind, DeviceKind::Phone | DeviceKind::Tablet)
}

fn forget_local(id: &str) {
    let mut state = lock(&STATE);
    state.chats.remove(id);
    for job in state.jobs.iter().filter(|j| j.peer == id) {
        job.cancel.cancel();
    }
    state.jobs.retain(|j| j.peer != id);
    if state.just_paired.as_deref() == Some(id) {
        state.just_paired = None;
    }
}

/// Guarda a mensagem na conversa; `false` se ela já estava lá (reenviada
/// depois de uma queda).
fn remember(id: &str, text: &Text, outgoing: bool) -> bool {
    let mut state = lock(&STATE);
    let chat = state.chats.entry(id.into()).or_default();
    if chat.iter().any(|m| m.id == text.id) {
        return false;
    }
    chat.push(ChatMessage { id: text.id.clone(), outgoing, body: text.body.clone(), time: text.time });
    if chat.len() > MAX_MESSAGES {
        chat.remove(0);
    }
    true
}

// --------------------------------------------------------------- enviar

/// "foto.jpg" ou "foto.jpg e mais 2".
fn files_label(paths: &[PathBuf]) -> String {
    let first = paths.first().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy();
    match paths.len() {
        0 | 1 => first.into_owned(),
        n => format!("{first} {} {}", tr("and", "e mais"), format_args!("{}{}", n - 1, tr(" more", ""))),
    }
}

fn enqueue(peer: &str, what: Payload) {
    let mut state = lock(&STATE);
    state.counter += 1;
    let job = Job {
        number: state.counter,
        peer: peer.into(),
        what,
        since: Instant::now(),
        cancel: CancelToken::default(),
        done: 0,
        total: 0,
    };
    let files = matches!(job.what, Payload::Files(_));
    state.jobs.push_back(job);
    drop(state);
    if APP.get().is_some_and(|a| a.node.session(peer).is_some()) {
        drain(peer.into());
    } else if files {
        notify(
            &peer_name(peer),
            tr(
                "Out of reach. Open KalangOS Link on it and the files will be sent.",
                "Fora de alcance. Abra o KalangOS Link nele e os arquivos serão enviados.",
            ),
            Vec::new(),
        );
    }
}

/// Envia a fila do aparelho, um item por vez, enquanto ele estiver conectado.
fn drain(peer: String) {
    if !lock(&STATE).sending.insert(peer.clone()) {
        return;
    }
    let _ = std::thread::Builder::new().name("envio".into()).spawn(move || {
        loop {
            let next = {
                let mut state = lock(&STATE);
                let next = state.jobs.iter().find(|j| j.peer == peer).map(|j| (j.number, j.what.clone(), j.cancel.clone()));
                let session = APP.get().and_then(|a| a.node.session(&peer));
                match (next, session) {
                    (Some(job), Some(session)) => (job, session),
                    // Na mesma trava: um item novo depois daqui abre outra thread.
                    _ => {
                        state.sending.remove(&peer);
                        return;
                    }
                }
            };
            let ((number, what, cancel), session) = next;
            let result = match &what {
                Payload::Text(text) => session.send_text(text),
                Payload::Files(paths) => session.send_files(paths, &cancel, |done, total| {
                    if let Some(job) = lock(&STATE).jobs.iter_mut().find(|j| j.number == number) {
                        (job.done, job.total) = (done, total);
                    }
                }),
            };
            // Caiu no meio: fica na fila e sai quando ele voltar. Um erro de
            // disco (arquivo apagado) com a conexão viva não adianta repetir.
            if session.is_closed() && !cancel.is_cancelled() && matches!(result, Err(Error::Io(_) | Error::Closed | Error::Timeout)) {
                if let Some(job) = lock(&STATE).jobs.iter_mut().find(|j| j.number == number) {
                    job.done = 0;
                }
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            lock(&STATE).jobs.retain(|j| j.number != number);
            if let Payload::Files(paths) = &what {
                match result {
                    Ok(()) => {
                        notify(
                            &format!("{} {}", tr("Sent to", "Enviado para"), session.peer().name),
                            &files_label(paths),
                            Vec::new(),
                        );
                    }
                    Err(Error::Cancelled) => {}
                    Err(e) => failed(&peer, reason(&e)),
                }
            }
        }
    });
}

fn reason(e: &Error) -> &'static str {
    match e {
        Error::Refused(Reason::Declined) => tr("declined the files.", "recusou os arquivos."),
        Error::Refused(Reason::NoSpace) => tr("has not enough space.", "está sem espaço."),
        Error::Refused(Reason::Expired) | Error::Timeout => tr("did not answer.", "não respondeu."),
        Error::Refused(Reason::TooMuch) => tr("can't receive that many files at once.", "não recebe tantos arquivos de uma vez."),
        _ => tr("did not get the files. Try again.", "não recebeu os arquivos. Tente de novo."),
    }
}

fn failed(peer: &str, why: &str) {
    notify(tr("Not sent", "Não enviado"), &format!("{} {why}", peer_name(peer)), Vec::new());
}

fn peer_name(id: &str) -> String {
    APP.get()
        .and_then(|a| a.node.peers().get(id).ok().flatten())
        .map_or_else(|| tr("The device", "O aparelho").into(), |p| p.name)
}

// -------------------------------------------------------------- receber

struct Events;

impl Handler for Events {
    fn confirm_pairing(&self, name: &str, code: &str) -> bool {
        let (tx, rx) = channel();
        {
            let mut state = lock(&STATE);
            if state.pairing_until.is_none() {
                return false;
            }
            state.question = Some(Question { name: name.into(), code: code.into(), answer: tx });
        }
        let yes = rx.recv_timeout(ANSWER).unwrap_or(false);
        lock(&STATE).question = None;
        yes
    }

    fn pairing_ended(&self, result: Result<&Peer, &Error>) {
        let mut state = lock(&STATE);
        state.question = None;
        if let Ok(peer) = result {
            // O pareamento vale para um aparelho: a página volta para a lista.
            state.pairing_until = None;
            state.just_paired = Some(peer.id());
        }
    }

    fn connected(&self, session: &Session) {
        drain(session.peer().id());
    }

    fn forgotten(&self, peer: &Peer) {
        forget_local(&peer.id());
    }

    fn text(&self, from: &Peer, text: &Text) {
        if !remember(&from.id(), text, false) {
            return;
        }
        let mut actions = vec![("copy", tr("Copy", "Copiar"), OnAction::Copy(text.body.clone()))];
        if let Some(url) = link_in(&text.body) {
            actions.insert(0, ("link", tr("Open link", "Abrir link"), OnAction::Link(url)));
        }
        notify(&from.name, &names::visible(&text.body), actions);
    }

    fn offer(&self, from: &Peer, offer: &Incoming) -> Result<PathBuf, Reason> {
        let app = APP.get().ok_or(Reason::Other)?;
        if !from.mine {
            let (tx, rx) = channel();
            let mut body = offered_label(offer);
            if offer.files.iter().any(|f| names::runs_code(&f.name)) {
                body.push('\n');
                body.push_str(tr("Contains a program.", "Contém um programa."));
            }
            let title = format!("{} {}", from.name, tr("wants to send files", "quer enviar arquivos"));
            let id = notify(
                &title,
                &body,
                vec![
                    ("accept", tr("Accept", "Aceitar"), OnAction::Offer(tx.clone())),
                    ("decline", tr("Decline", "Recusar"), OnAction::Offer(tx)),
                ],
            );
            // O outro lado pode desistir enquanto a pessoa pensa.
            let start = Instant::now();
            let accepted = loop {
                match rx.recv_timeout(Duration::from_millis(300)) {
                    Ok(yes) => break yes,
                    // Fechou o aviso sem responder.
                    Err(RecvTimeoutError::Disconnected) => break false,
                    Err(_) if offer.cancel.is_cancelled() || start.elapsed() > ANSWER => break false,
                    Err(_) => {}
                }
            };
            if let Some(id) = id {
                close_notification(id);
            }
            if !accepted {
                return Err(if start.elapsed() > ANSWER { Reason::Expired } else { Reason::Declined });
            }
        }
        fs::create_dir_all(&app.downloads).map_err(|_| Reason::Other)?;
        Ok(app.downloads.clone())
    }

    fn finished(&self, from: &Peer, offer: &Incoming, saved: &[PathBuf], result: &kalango_link::Result<()>) {
        if saved.is_empty() {
            return;
        }
        let title = match (result, saved) {
            (Err(_), _) => format!(
                "{} {}/{}",
                tr("The connection was lost. Files received:", "A conexão caiu. Arquivos recebidos:"),
                saved.len(),
                offer.files.len()
            ),
            (Ok(()), _) => format!("{} {}", tr("Received from", "Recebido de"), from.name),
        };
        let mut actions = vec![("folder", tr("Open folder", "Abrir pasta"), OnAction::OpenFolder(saved[0].clone()))];
        // Programas não ganham o atalho de abrir.
        if let [one] = saved {
            if !names::runs_code(&one.to_string_lossy()) {
                actions.insert(0, ("open", tr("Open", "Abrir"), OnAction::Open(one.clone())));
            }
        }
        notify(&title, &files_label(saved), actions);
    }

    fn screen(&self, from: &Peer, ask: &Ask) -> Result<Grant, Reason> {
        if remote::locked() {
            return Err(Reason::Locked);
        }
        {
            let mut sharing = lock(&SHARING);
            if sharing.is_some() {
                return Err(Reason::Busy);
            }
            *sharing = Some(Sharing { ask: ask.id.clone(), cancel: ask.cancel.clone(), notice: None });
        }
        // A página de conectar não fica aberta para quem vai mexer aqui.
        if let Some(app) = APP.get() {
            stop_pairing(&mut lock(&STATE), app);
        }
        let control = confirm_screen(from, ask)?;
        let local = remote::start(control).map_err(|e| {
            eprintln!("kalango-shell: dispositivos: tela: {e}");
            Reason::Other
        })?;
        let title = if control {
            tr("is controlling this computer", "está controlando este computador")
        } else {
            tr("is seeing this screen", "está vendo esta tela")
        };
        let notice = notify_critical(
            &format!("{} {title}", from.name),
            tr("Press Super+Esc to stop.", "Aperte Super+Esc para parar."),
            vec![("stop", tr("Stop", "Parar"), OnAction::Stop(ask.cancel.clone()))],
        );
        // Sem o aviso na tela não se mostra nada.
        let (Some(notice), Some(owner)) = (notice, notice_owner()) else { return Err(Reason::Other) };
        if let Some(sharing) = lock(&SHARING).as_mut() {
            sharing.notice = Some(notice);
        }
        let (id, cancel) = (from.id(), ask.cancel.clone());
        std::thread::spawn(move || guard_screen(&id, &owner, &cancel));
        Ok(Grant { control, local })
    }

    fn screen_ended(&self, _: &Peer, ask: &Ask, _: &kalango_link::Result<()>) {
        // Para o `guard_screen`, se o fim veio do outro lado.
        ask.cancel.cancel();
        let mut sharing = lock(&SHARING);
        if sharing.as_ref().is_some_and(|s| s.ask == ask.id) {
            let notice = sharing.take().and_then(|s| s.notice);
            drop(sharing);
            if let Some(id) = notice {
                close_notification(id);
            }
        }
    }
}

// ----------------------------------------------------------------- tela

/// Pergunta se o aparelho pode ver (e controlar) esta tela.
fn confirm_screen(from: &Peer, ask: &Ask) -> Result<bool, Reason> {
    let (tx, rx) = channel();
    let button = |key, label| (key, label, OnAction::Screen(tx.clone()));
    let mut buttons = vec![button("view", tr("Only see", "Só ver")), button("decline", tr("Decline", "Recusar"))];
    if ask.control {
        buttons.insert(0, button("control", tr("See and control", "Ver e controlar")));
    }
    let title = format!("{} {}", from.name, tr("wants to see this screen", "quer ver esta tela"));
    let body = tr("Everything on the screen will be visible there.", "Tudo o que estiver na tela vai aparecer lá.");
    let notice = notify_critical(&title, body, buttons).ok_or(Reason::Other)?;
    drop(tx);
    let start = Instant::now();
    let answer = loop {
        match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(Some(control)) => break Ok(control && ask.control),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => break Err(Reason::Declined),
            Err(_) if ask.cancel.is_cancelled() => break Err(Reason::Declined),
            Err(_) if start.elapsed() > SCREEN_ANSWER => break Err(Reason::Expired),
            Err(_) => {}
        }
    };
    close_notification(notice);
    answer
}

/// Encerra se a tela for bloqueada, se o aviso não puder mais aparecer (o
/// servidor de notificações caiu) ou se o aparelho deixou de ser da pessoa.
fn guard_screen(peer: &str, owner: &str, cancel: &CancelToken) {
    while !cancel.is_cancelled() {
        std::thread::sleep(Duration::from_secs(1));
        let mine = APP.get().and_then(|a| a.node.peers().get(peer).ok().flatten()).is_some_and(|p| p.mine);
        if remote::locked() || !mine || notice_owner().as_deref() != Some(owner) {
            cancel.cancel();
        }
    }
}

/// Quem está mostrando as notificações agora.
fn notice_owner() -> Option<String> {
    let reply = bus()?
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetNameOwner",
            &(BUS,),
        )
        .ok()?;
    reply.body().deserialize().ok()
}

/// Janela da tela de um aparelho (`kalango-shell --tela=ID`): a conexão do
/// pedido vira a ponta local da [`kalango_link::screen`]. No fim vai um
/// `{"c":"end","why":...}`.
fn view_screen(stream: &UnixStream, device: &str) {
    let _ = stream.set_read_timeout(None);
    let tell = |what: Value| {
        let _ = screen::write_packet(stream, screen::CONTROL, what.to_string().as_bytes());
    };
    let end = |why: &str| tell(json!({ "c": "end", "why": why }));
    if !lock(&VIEWING).insert(device.into()) {
        return end("open");
    }
    // Só depois de ele responder: um celular suspenso parece conectado, e a
    // janela pediria para aceitar num app que não está lá.
    let session = APP.get().and_then(|a| a.node.live_session(device));
    if let Some(peer) = APP.get().and_then(|a| a.node.peers().get(device).ok().flatten()) {
        tell(json!({ "c": "about", "name": peer.name, "phone": is_phone(&peer) }));
    }
    let why = match session {
        None => "away",
        Some(session) if !session.supports("screen") => "old",
        Some(session) => match session.view_screen(true, &CancelToken::default(), stream) {
            Ok(()) | Err(Error::Cancelled) => "ended",
            Err(Error::Refused(Reason::Declined)) => "declined",
            Err(Error::Refused(Reason::Expired) | Error::Timeout) => "timeout",
            Err(Error::Refused(Reason::Locked)) => "locked",
            Err(Error::Refused(Reason::Busy)) => "busy",
            Err(Error::Refused(Reason::NotMine)) => "not-mine",
            Err(Error::Refused(_)) => "failed",
            Err(_) => "lost",
        },
    };
    lock(&VIEWING).remove(device);
    end(why);
}

fn offered_label(offer: &Incoming) -> String {
    let names: Vec<PathBuf> = offer.files.iter().map(|f| PathBuf::from(&f.name)).collect();
    format!("{} · {}", files_label(&names), size_label(offer.total))
}

/// "4,2 MB" (vírgula em português).
fn size_label(bytes: u64) -> String {
    let text = match bytes {
        0..=999_999 => format!("{} kB", bytes.div_ceil(1000)),
        1_000_000..=999_999_999 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    };
    if tr("en", "pt") == "pt" { text.replace('.', ",") } else { text }
}

/// O primeiro endereço da web da mensagem (só http e https: outro esquema
/// poderia abrir um programa).
fn link_in(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(|w| w.trim_end_matches(['.', ',', ')', ';']).to_string())
}

// --------------------------------------------------------- notificações

const BUS: &str = crate::shell::notifications::BUS_NAME;
const OBJECT: &str = crate::shell::notifications::OBJECT_PATH;

/// Uma conexão só: o servidor devolve os cliques a quem notificou.
fn bus() -> Option<&'static zbus::blocking::Connection> {
    static CONNECTION: OnceLock<Option<zbus::blocking::Connection>> = OnceLock::new();
    CONNECTION.get_or_init(|| zbus::blocking::Connection::session().ok()).as_ref()
}

fn notify(title: &str, body: &str, actions: Vec<(&str, &str, OnAction)>) -> Option<u32> {
    notify_with(title, body, actions, HashMap::new())
}

/// Fica por cima de tudo até ser respondida, mesmo com o "Não perturbe"; um
/// clique fora dos botões não a fecha.
fn notify_critical(title: &str, body: &str, actions: Vec<(&str, &str, OnAction)>) -> Option<u32> {
    notify_with(title, body, actions, HashMap::from([("urgency", 2u8.into()), ("resident", true.into())]))
}

fn notify_with(
    title: &str,
    body: &str,
    actions: Vec<(&str, &str, OnAction)>,
    hints: HashMap<&str, zbus::zvariant::Value<'_>>,
) -> Option<u32> {
    // O corpo aceita marcação: o texto que veio do outro aparelho não pode.
    let body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let labels: Vec<&str> = actions.iter().flat_map(|(key, label, _)| [*key, *label]).collect();
    // Trava antes de notificar: o clique não chega antes de a ação existir.
    let mut table = lock(&ACTIONS);
    let reply = bus()?
        .call_method(
            Some(BUS),
            OBJECT,
            Some(BUS),
            "Notify",
            &(tr("Devices", "Dispositivos"), 0u32, "phone", title, body, &labels, hints, -1i32),
        )
        .inspect_err(|e| eprintln!("kalango-shell: dispositivos: notificação: {e}"))
        .ok()?;
    let id: u32 = reply.body().deserialize().ok()?;
    if !actions.is_empty() {
        table.insert(id, actions.into_iter().map(|(key, _, what)| (key.to_string(), what)).collect());
    }
    Some(id)
}

fn close_notification(id: u32) {
    lock(&ACTIONS).remove(&id);
    if let Some(bus) = bus() {
        let _ = bus.call_method(Some(BUS), OBJECT, Some(BUS), "CloseNotification", &(id,));
    }
}

/// Espera os cliques nos botões das notificações, e as fechadas sem clique.
fn watch_actions() {
    let Some(bus) = bus() else { return };
    let Ok(proxy) = zbus::blocking::Proxy::new(bus, BUS, OBJECT, BUS) else { return };
    let Ok(signals) = proxy.receive_all_signals() else { return };
    for signal in signals {
        let member = signal.header().member().map(|m| m.to_string()).unwrap_or_default();
        if member == "NotificationClosed" {
            let Ok((id, _)) = signal.body().deserialize::<(u32, u32)>() else { continue };
            // As perguntas são recusadas ao soltar o canal da resposta.
            for (_, action) in lock(&ACTIONS).remove(&id).unwrap_or_default() {
                if let OnAction::Stop(cancel) = action {
                    cancel.cancel();
                }
            }
            continue;
        }
        if member != "ActionInvoked" {
            continue;
        }
        let Ok((id, key)) = signal.body().deserialize::<(u32, String)>() else { continue };
        let Some(actions) = lock(&ACTIONS).remove(&id) else { continue };
        let Some((_, action)) = actions.into_iter().find(|(k, _)| *k == key) else { continue };
        act(&key, action);
    }
}

fn act(key: &str, action: OnAction) {
    let launch = |program: &str, arg: &std::ffi::OsStr| {
        let _ = Command::new(program)
            .arg(arg)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .map(|mut child| std::thread::spawn(move || child.wait()));
    };
    match action {
        OnAction::Offer(answer) => {
            let _ = answer.send(key == "accept");
        }
        OnAction::Screen(answer) => {
            let _ = answer.send(match key {
                "control" => Some(true),
                "view" => Some(false),
                _ => None,
            });
        }
        OnAction::Stop(cancel) => cancel.cancel(),
        OnAction::Open(path) => launch("xdg-open", path.as_os_str()),
        OnAction::OpenFolder(path) => launch("thunar", path.parent().unwrap_or(&path).as_os_str()),
        OnAction::Link(url) => launch("xdg-open", url.as_ref()),
        OnAction::Copy(text) => {
            // Pela entrada: o texto não aparece na lista de processos.
            if let Ok(mut child) = Command::new("wl-copy").stdin(Stdio::piped()).spawn() {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                std::thread::spawn(move || child.wait());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_abre_links_da_web() {
        assert_eq!(link_in("veja https://kalangos.org/x."), Some("https://kalangos.org/x".into()));
        assert_eq!(link_in("file:///etc/passwd javascript:x"), None);
    }

    #[test]
    fn tamanhos_curtos() {
        assert_eq!(size_label(1), "1 kB");
        assert!(size_label(4_200_000).starts_with('4') && size_label(4_200_000).ends_with("2 MB"));
    }

    #[test]
    fn mensagem_reenviada_entra_uma_vez() {
        let text = Text { id: "m1".into(), body: "oi".into(), time: 1 };
        assert!(remember("teste-repetida", &text, false));
        assert!(!remember("teste-repetida", &text, false));
    }
}
