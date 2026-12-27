//! Aviso do firewall: um programa passou a esperar conexões de outros
//! computadores numa porta que o firewall bloqueia.
//!
//! A área de trabalho olha a cada 5 s as portas TCP em escuta
//! (`/proc/net/tcp` e `tcp6`) e as UDP abertas para qualquer um
//! (`/proc/net/udp` e `udp6`: jogos e o Remote Play do Steam recebem por UDP)
//! fora do próprio computador (não `127.0.0.1` nem `::1`). Porta nova, bloqueada e vista duas vezes seguidas (não é um
//! programa que abriu e fechou) → pergunta pelo zenity se libera, com o nome
//! do programa. "Permitir" = `pkexec kalango-firewall permitir PORTA/tcp NOME`
//! (senha do administrador); "Manter bloqueado" fica anotado em
//! `~/.config/kalango/firewall-bloqueados` e não pergunta mais.
//!
//! Portas efêmeras (≥ 32768, sorteadas a cada execução) ficam de fora: cada
//! execução perguntaria de novo.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::common::i18n::tr;
use crate::settings::firewall;

/// Primeira porta efêmera do Linux (`ip_local_port_range`).
const EPHEMERAL: u16 = 32768;

/// Uma porta em escuta: número, protocolo e inode do socket (para achar o
/// programa).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener {
    pub port: u16,
    pub inode: u64,
    /// "tcp" ou "udp".
    pub proto: &'static str,
}

/// Portas UDP de serviços do próprio sistema que não pedem nada (DHCP, hora,
/// NetBIOS, SSDP, VPN L2TP e IPsec (o xl2tpd escuta na 1701 durante a VPN),
/// WS-Discovery, mDNS e LLMNR).
const UDP_SYSTEM: &[u16] = &[67, 68, 123, 137, 138, 500, 546, 547, 1701, 1900, 3702, 4500, 5353, 5355];

/// Lê `/proc/net/tcp*` (estado `0A`, em escuta) ou, com `udp`,
/// `/proc/net/udp*` (sem destino: recebe de qualquer um), fora do loopback.
pub fn parse_listeners(text: &str, udp: bool) -> Vec<Listener> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        // sl local remoto estado tx:rx tr:when retrnsmt uid timeout inode
        if f.len() < 10 {
            continue;
        }
        let listening = if udp {
            f[3] == "07" && f[2].split_once(':').is_some_and(|(a, p)| p == "0000" && a.bytes().all(|b| b == b'0'))
        } else {
            f[3] == "0A"
        };
        if !listening {
            continue;
        }
        let Some((addr, port)) = f[1].split_once(':') else { continue };
        if is_loopback(addr) {
            continue;
        }
        let (Ok(port), Ok(inode)) = (u16::from_str_radix(port, 16), f[9].parse::<u64>()) else { continue };
        if udp && UDP_SYSTEM.contains(&port) {
            continue;
        }
        let proto = if udp { "udp" } else { "tcp" };
        if !out.iter().any(|l: &Listener| l.port == port) {
            out.push(Listener { port, inode, proto });
        }
    }
    out
}

/// Endereço em hexadecimal do `/proc/net/tcp*` é do próprio computador.
fn is_loopback(addr: &str) -> bool {
    match addr.len() {
        // IPv4 com os bytes invertidos: 127.x.x.x termina em "7F".
        8 => addr.ends_with("7F"),
        // ::1 e ::ffff:127.x.x.x.
        32 => addr == "00000000000000000000000001000000" || (addr.starts_with("0000000000000000FFFF0000") && addr.ends_with("7F")),
        _ => false,
    }
}

/// Nome do programa dono do socket (só dá para ver os da própria pessoa;
/// serviços do sistema ficam sem nome).
fn owner(inode: u64) -> Option<String> {
    let target = format!("socket:[{inode}]");
    for proc in fs::read_dir("/proc").ok()?.flatten() {
        let Ok(fds) = fs::read_dir(proc.path().join("fd")) else { continue };
        for fd in fds.flatten() {
            if fs::read_link(fd.path()).is_ok_and(|l| l.to_string_lossy() == target) {
                return fs::read_to_string(proc.path().join("comm")).ok().map(|c| c.trim().to_string());
            }
        }
    }
    None
}

/// Nome conhecido de algumas portas (para serviços do sistema).
fn known(port: u16) -> Option<&'static str> {
    Some(match port {
        22 => "SSH",
        80 | 8080 => "Web (HTTP)",
        443 => "Web (HTTPS)",
        445 | 139 => "Samba",
        3389 => "RDP",
        5900 => "VNC",
        _ => return None,
    })
}

fn blocked_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("kalango/firewall-bloqueados"))
}

/// Portas que a pessoa mandou manter bloqueadas ("8000/tcp", "27015/udp").
fn blocked() -> HashSet<String> {
    blocked_file()
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|t| t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

fn remember_blocked(key: &str) {
    let Some(path) = blocked_file() else { return };
    let mut text = fs::read_to_string(&path).unwrap_or_default();
    text.push_str(&format!("{key}\n"));
    let _ = path.parent().map(fs::create_dir_all);
    let _ = fs::write(path, text);
}

/// Pergunta se libera a porta. `true` = Permitir.
fn ask(port: u16, proto: &str, name: &str) -> bool {
    let port = format!("{port}/{}", proto.to_uppercase());
    let en = format!(
        "<b>{name}</b> wants to receive connections from other computers (port {port}).\n\n\
         The firewall is blocking it. Allow only if you trust this program."
    );
    let pt = format!(
        "<b>{name}</b> quer receber conexões de outros computadores (porta {port}).\n\n\
         O firewall está bloqueando. Permita só se você confia neste programa."
    );
    let text = tr(&en, &pt);
    Command::new("zenity")
        .args([
            "--question",
            "--icon=security-medium",
            &format!("--title={}", tr("Firewall", "Firewall")),
            &format!("--text={text}"),
            &format!("--ok-label={}", tr("Allow", "Permitir")),
            &format!("--cancel-label={}", tr("Keep blocked", "Manter bloqueado")),
            "--width=420",
        ])
        .stdin(Stdio::null())
        .status()
        .inspect_err(|e| eprintln!("kalango-shell: firewall: zenity: {e}"))
        .is_ok_and(|s| s.success())
}

/// Escapa o nome para a marcação do zenity (Pango).
fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Começa a vigiar as portas (área de trabalho da sessão real).
pub fn start() {
    // Só o script do firewall precisa existir agora: o ufw pode chegar
    // depois (atualização instalada com a sessão aberta); sem ele não há
    // `firewall.conf` ligado e a volta não faz nada.
    if !std::path::Path::new(firewall::HELPER).exists() {
        return;
    }
    std::thread::spawn(|| {
        // Perguntadas nesta sessão (não repetir enquanto o programa roda) e
        // as vistas na volta anterior (só pergunta se continuar aberta).
        let mut asked: HashSet<String> = HashSet::new();
        let mut seen: HashSet<String> = HashSet::new();
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let Some(conf) = firewall::read().filter(|c| c.enabled) else {
                seen.clear();
                continue;
            };
            let mut now: Vec<Listener> = Vec::new();
            for (file, udp) in [("/proc/net/tcp", false), ("/proc/net/tcp6", false), ("/proc/net/udp", true), ("/proc/net/udp6", true)] {
                if let Ok(text) = fs::read_to_string(file) {
                    for l in parse_listeners(&text, udp) {
                        if !now.iter().any(|n| n.port == l.port && n.proto == l.proto) {
                            now.push(l);
                        }
                    }
                }
            }
            let ignored = blocked();
            let key = |l: &Listener| format!("{}/{}", l.port, l.proto);
            let candidates: Vec<Listener> = now
                .into_iter()
                .filter(|l| l.port < EPHEMERAL && !conf.covers(l.port, l.proto))
                .filter(|l| !ignored.contains(&key(l)) && !asked.contains(&key(l)))
                .collect();
            let previous = std::mem::replace(&mut seen, candidates.iter().map(key).collect());
            for l in candidates.into_iter().filter(|l| previous.contains(&key(l))) {
                let k = key(&l);
                asked.insert(k.clone());
                let name = owner(l.inode)
                    .or_else(|| known(l.port).map(str::to_string))
                    .unwrap_or_else(|| tr("A system service", "Um serviço do sistema").to_string());
                eprintln!("kalango-shell: firewall: porta {k} ({name}) aberta e bloqueada; perguntando");
                if ask(l.port, l.proto, &escape(&name)) {
                    let ok = firewall::helper(&["permitir", &k, &name]);
                    // O aviso da barra é do módulo de captura, que só existe no Linux.
                    #[cfg(target_os = "linux")]
                    {
                        let (en, pt) = (
                            format!("Port {k} allowed in the firewall"),
                            format!("Porta {k} liberada no firewall"),
                        );
                        crate::shell::capture::notify(if ok {
                            tr(&en, &pt)
                        } else {
                            tr("The firewall was not changed", "O firewall não foi alterado")
                        });
                    }
                    #[cfg(not(target_os = "linux"))]
                    let _ = ok;
                } else {
                    remember_blocked(&k);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portas_em_escuta_fora_do_loopback() {
        let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 00000000:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 1111 1 0 100 0 0 10 0\n\
   1: 0100007F:0277 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 2222 1 0 100 0 0 10 0\n\
   2: 0F02000A:1F40 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 3333 1 0 100 0 0 10 0\n\
   3: 0F02000A:D2A4 0102000A:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 4444 1 0 100 0 0 10 0\n";
        assert_eq!(
            parse_listeners(tcp, false),
            [Listener { port: 22, inode: 1111, proto: "tcp" }, Listener { port: 8000, inode: 3333, proto: "tcp" }]
        );
        let tcp6 = "  sl  local_address remote_address st\n\
   0: 00000000000000000000000001000000:0277 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 5555 1\n\
   1: 00000000000000000000000000000000:0016 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 6666 1\n";
        assert_eq!(parse_listeners(tcp6, false), [Listener { port: 22, inode: 6666, proto: "tcp" }]);
        // UDP: servidor de jogo (27015) sim; DHCP do sistema, loopback e
        // socket "conectado" (cliente falando com um servidor) não.
        let udp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops\n\
   1: 00000000:699F 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 7777 2 0 0\n\
   2: 00000000:0044 00000000:0000 07 00000000:00000000 00:00000000 00000000     0        0 8888 2 0 0\n\
   3: 0100007F:1F90 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 9999 2 0 0\n\
   4: 0F02000A:1F41 08080808:0035 01 00000000:00000000 00:00000000 00000000  1000        0 1234 2 0 0\n";
        assert_eq!(parse_listeners(udp, true), [Listener { port: 27039, inode: 7777, proto: "udp" }]);
    }
}
