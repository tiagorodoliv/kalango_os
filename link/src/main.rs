//! `kalango-link`: a ligação com outros aparelhos pelo terminal.
//!
//! Serve para testar o protocolo antes da interface e dos apps:
//!
//! ```text
//! kalango-link servir [--porta N] [--pasta DIR] [--parear]
//! kalango-link procurar                           aparelhos na rede
//! kalango-link parear ENDEREÇO | CONVITE
//! kalango-link mensagem APARELHO ENDEREÇO TEXTO
//! kalango-link enviar APARELHO ENDEREÇO ARQUIVO...
//! kalango-link listar | remover APARELHO | meu APARELHO sim|nao
//! ```
//!
//! `--parear` aceita um aparelho novo por 10 minutos e mostra o convite (o
//! texto do QR code). ENDEREÇO = `ip` ou `ip:porta`; APARELHO = nome ou
//! identificador. Os dados ficam em `~/.local/share/kalango/dispositivos` (ou
//! `$KALANGO_LINK_DIR`).

use std::io::{BufRead, Write};
use std::net::{IpAddr, TcpListener, UdpSocket};
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kalango_link::invite::{self, Invite};
use kalango_link::message::{DeviceKind, Platform, Reason, Text};
use kalango_link::names;
use kalango_link::node::{Handler, Node};
use kalango_link::peers::Peer;
use kalango_link::session::{CancelToken, Session};
use kalango_link::transfer::Incoming;
use kalango_link::{Error, Result, PORT, SERVICE};

const USAGE: &str = "uso: kalango-link servir [--porta N] [--pasta DIR] [--parear] | procurar | listar\n\
     \x20    | parear ENDEREÇO|CONVITE | mensagem APARELHO ENDEREÇO TEXTO\n\
     \x20    | enviar APARELHO ENDEREÇO ARQUIVO... | remover APARELHO | meu APARELHO sim|nao";

/// Uma pergunta por vez no terminal.
static ASKING: Mutex<()> = Mutex::new(());

/// Pergunta sim/não; entrada fechada conta como não.
fn ask(question: &str) -> bool {
    let _one = ASKING.lock();
    print!("{question} [s/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).is_ok() && matches!(line.trim(), "s" | "S" | "sim")
}

struct Terminal {
    downloads: PathBuf,
}

impl Handler for Terminal {
    fn confirm_pairing(&self, name: &str, code: &str) -> bool {
        ask(&format!("Pedido de pareamento de \"{name}\".\n\n    {code}\n\nO número é igual no outro aparelho?"))
    }
    fn pairing_ended(&self, result: std::result::Result<&Peer, &Error>) {
        match result {
            Ok(peer) => println!("pareado: {}  {}", peer.id(), peer.name),
            Err(e) => println!("pareamento não concluído: {e}"),
        }
    }
    fn text(&self, from: &Peer, text: &Text) {
        // Linha por linha: cada uma sem sequências de controle do terminal.
        for line in text.body.lines() {
            println!("{}: {}", from.name, names::visible(line));
        }
    }
    fn offer(&self, from: &Peer, offer: &Incoming) -> std::result::Result<PathBuf, Reason> {
        for f in &offer.files {
            let warning = if names::runs_code(&f.name) { "  [CUIDADO: é um programa]" } else { "" };
            println!("  {} ({} bytes){warning}", f.name, f.size);
        }
        if from.mine || ask(&format!("Receber {} arquivo(s) de {}?", offer.files.len(), from.name)) {
            Ok(self.downloads.clone())
        } else {
            Err(Reason::Declined)
        }
    }
    fn finished(&self, from: &Peer, _: &Incoming, saved: &[PathBuf], result: &Result<()>) {
        for f in saved {
            println!("salvo: {}", f.display());
        }
        if let Err(e) = result {
            println!("envio de {} não concluído: {e}", from.name);
        }
    }
}

/// Anúncio mDNS pelo Avahi, retirado quando o valor é descartado.
struct Announcement(Child);

impl Announcement {
    fn start(name: &str, port: u16, id: &str) -> std::io::Result<Self> {
        Command::new("avahi-publish")
            .args(["-s", "--", name, SERVICE, &port.to_string(), &format!("id={id}")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(Self)
    }
}

impl Drop for Announcement {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| ".".into(), PathBuf::from)
}

fn data_dir() -> PathBuf {
    std::env::var_os("KALANGO_LINK_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_DATA_HOME").map(|d| PathBuf::from(d).join("kalango/dispositivos")))
        .unwrap_or_else(|| home().join(".local/share/kalango/dispositivos"))
}

fn device_name() -> String {
    std::env::var("KALANGO_LINK_NOME").ok().unwrap_or_else(|| {
        std::fs::read_to_string("/proc/sys/kernel/hostname").map_or("KalangOS".into(), |s| s.trim().into())
    })
}

/// Endereço deste computador na rede local. O `connect` de um UDP só escolhe a
/// rota: nada é enviado.
fn local_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    socket.local_addr().ok().map(|a| a.ip())
}

/// Endereço sem porta ganha a padrão (IPv6 com porta vai entre colchetes).
fn with_port(addr: &str) -> String {
    match addr.parse::<std::net::IpAddr>() {
        Ok(ip) => std::net::SocketAddr::new(ip, PORT).to_string(),
        Err(_) if addr.contains(':') => addr.into(),
        Err(_) => format!("{addr}:{PORT}"),
    }
}

/// Acha um pareado pelo identificador ou pelo nome, se só um o tiver.
fn find_peer(node: &Node, wanted: &str) -> Result<Peer> {
    let list = node.peers().list()?;
    if let Some(p) = list.iter().find(|p| p.id() == wanted) {
        return Ok(p.clone());
    }
    let mut same: Vec<_> = list.into_iter().filter(|p| p.name.eq_ignore_ascii_case(wanted)).collect();
    match same.len() {
        1 => Ok(same.remove(0)),
        0 => Err(Error::NotPaired),
        _ => Err(Error::Protocol("há mais de um com esse nome: use o identificador (listar)".into())),
    }
}

fn serve(node: &Node, mut args: &[&str]) -> Result<()> {
    let (mut port, mut downloads, mut pairing) = (PORT, home().join("Downloads"), false);
    loop {
        args = match args {
            [] => break,
            ["--parear", rest @ ..] => {
                pairing = true;
                rest
            }
            ["--porta", n, rest @ ..] => {
                port = n.parse().map_err(|_| Error::Protocol(USAGE.into()))?;
                rest
            }
            ["--pasta", d, rest @ ..] => {
                downloads = d.into();
                rest
            }
            _ => return Err(Error::Protocol(USAGE.into())),
        };
    }
    // [::] também atende IPv4, exceto com o IPv6 desligado no sistema.
    let listener = TcpListener::bind(("::", port)).or_else(|_| TcpListener::bind(("0.0.0.0", port)))?;
    let port = listener.local_addr()?.port();
    // O nome do computador só vai para a rede enquanto ele aceita parear.
    let public = if pairing { device_name() } else { node.id() };
    let _announcement = Announcement::start(&public, port, &node.id())
        .inspect_err(|e| eprintln!("sem anúncio na rede (avahi-publish): {e}"));
    println!("{} ({}) atendendo na porta {port}", device_name(), node.id());
    if pairing {
        let addresses = local_address().into_iter().collect();
        let invite = node.open_pairing(Duration::from_secs(600), addresses, port, "")?;
        println!("convite: {}", invite.to_url());
    }
    let handler: Arc<dyn Handler> = Arc::new(Terminal { downloads });
    node.serve(&listener, &handler);
    Ok(())
}

/// Liga para um pareado; quem usa a sessão deve encerrá-la.
fn connect(node: &Node, who: &str, address: &str) -> Result<Session> {
    let peer = find_peer(node, who)?;
    let handler: Arc<dyn Handler> = Arc::new(Terminal { downloads: home().join("Downloads") });
    node.connect(with_port(address), &peer.id(), &handler)
}

fn run(args: &[&str]) -> Result<()> {
    let node = Node::open(&data_dir(), &device_name(), DeviceKind::Desktop, Platform::Kalangos)?;
    match args {
        ["servir", rest @ ..] => serve(&node, rest)?,
        ["procurar"] => {
            let status = Command::new("avahi-browse").args(["-tpr", SERVICE]).status()?;
            if !status.success() {
                return Err(Error::Protocol("o avahi-browse falhou".into()));
            }
        }
        ["listar"] => {
            for p in node.peers().list()? {
                println!("{}  {}", p.id(), if p.mine { format!("{} (meu)", p.name) } else { p.name });
            }
        }
        ["parear", link] if link.starts_with(invite::PAGE) => {
            let invite = Invite::parse(link)?;
            if !ask(&format!("Conectar a \"{}\"?", invite.name)) {
                return Err(Error::Refused(Reason::Declined));
            }
            let peer = node.pair_with_invite(&invite)?;
            println!("pareado: {}  {}", peer.id(), peer.name);
        }
        ["parear", address] => {
            let peer = node.pair_with_code(with_port(address), |name, code| {
                ask(&format!("Parear com \"{name}\".\n\n    {code}\n\nO número é igual no outro aparelho?"))
            })?;
            println!("pareado: {}  {}", peer.id(), peer.name);
        }
        ["mensagem", who, address, text] => {
            let session = connect(&node, who, address)?;
            session.send_text(&Session::new_text(text)?)?;
            session.close();
        }
        ["enviar", who, address, files @ ..] if !files.is_empty() => {
            let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
            let session = connect(&node, who, address)?;
            let mut shown = None;
            session.send_files(&files, &CancelToken::default(), |done, total| {
                let percent = done as u128 * 100 / u128::from(total.max(1));
                if shown.replace(percent) != Some(percent) {
                    eprint!("\r{percent}%");
                }
            })?;
            eprintln!();
            session.close();
        }
        ["meu", who, answer @ ("sim" | "nao")] => {
            node.peers().update(&find_peer(&node, who)?.id(), |p| p.mine = *answer == "sim")?;
        }
        ["remover", who] => {
            node.forget(&find_peer(&node, who)?.id())?;
        }
        _ => return Err(Error::Protocol(USAGE.into())),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kalango-link: {e}");
            ExitCode::FAILURE
        }
    }
}
