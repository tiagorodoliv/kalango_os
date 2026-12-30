//! Envio e recebimento de arquivos dentro de uma sessão.
//!
//! O nome vem do outro aparelho e passa por [`names::file`] antes de chegar à
//! interface: a pessoa vê exatamente o que será gravado. Um arquivo existente
//! nunca é substituído, e um incompleto é apagado.
//!
//! Quem recebe confirma os pedaços gravados ([`Message::Ack`]) e quem envia
//! deixa no máximo [`WINDOW`] sem confirmação.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::channel::{MAX_CHUNK, PERSON_TIMEOUT};
use crate::message::{FileInfo, Message, Reason};
use crate::names;
use crate::node::Handler;
use crate::peers::Peer;
use crate::session::{CancelToken, Event, Request, REPLY, WINDOW};
use crate::{random, to_hex, Error, Result};

/// Arquivos por oferta.
pub const MAX_FILES: usize = 1000;
/// Confirma a cada tantos pedaços (menor que a janela, senão os dois param).
const ACK_EVERY: usize = WINDOW / 4;
/// Espaço que sempre sobra no disco: sem ele a sessão da pessoa trava.
#[cfg(unix)]
const DISK_MARGIN: u64 = 200 * 1024 * 1024;

/// Uma oferta de arquivos recebida.
pub struct Incoming {
    /// Identifica a oferta nas chamadas do [`Handler`].
    pub id: String,
    /// Nomes já limpos e tamanhos.
    pub files: Vec<FileInfo>,
    /// Soma dos tamanhos, em bytes.
    pub total: u64,
    /// Cancela o recebimento. Também muda sozinho quando o outro lado desiste:
    /// a interface deve fechar a pergunta.
    pub cancel: CancelToken,
}

impl Incoming {
    /// `None` se a oferta passa dos limites.
    pub(crate) fn new(mut files: Vec<FileInfo>) -> Option<Self> {
        if files.is_empty() || files.len() > MAX_FILES {
            return None;
        }
        let total = files.iter().try_fold(0u64, |sum, f| sum.checked_add(f.size))?;
        for f in &mut files {
            f.name = names::file(&f.name);
        }
        Some(Self { id: to_hex(&random::<8>().ok()?), files, total, cancel: CancelToken::default() })
    }
}

// ---------------------------------------------------------------- enviar

pub(crate) fn send(request: &Request, paths: &[PathBuf], progress: impl FnMut(u64, u64)) -> Result<()> {
    if paths.len() > MAX_FILES {
        return Err(Error::Refused(Reason::TooMuch));
    }
    let mut opened = Vec::new();
    let mut files = Vec::new();
    for path in paths {
        // Antes de abrir: abrir um FIFO esperaria para sempre.
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            return Err(Error::Protocol(format!("{} não é um arquivo", path.display())));
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        files.push(FileInfo { name, size: meta.len() });
        opened.push(path);
    }
    request.send(&Message::Offer { files: files.clone() })?;
    match request.next(Instant::now() + PERSON_TIMEOUT)? {
        Event::Message(Message::Accept) => {}
        event => return refused(event),
    }
    let result = send_data(request, &opened, &files, progress);
    if matches!(result, Err(Error::Io(_) | Error::Protocol(_))) {
        let _ = request.send(&Message::Cancel);
    }
    result
}

fn refused<T>(event: Event) -> Result<T> {
    match event {
        Event::Message(Message::Refuse { reason }) => Err(Error::Refused(reason)),
        _ => Err(Error::Protocol("resposta inesperada ao envio".into())),
    }
}

fn send_data(
    request: &Request,
    paths: &[&PathBuf],
    files: &[FileInfo],
    mut progress: impl FnMut(u64, u64),
) -> Result<()> {
    let total: u64 = files.iter().map(|f| f.size).sum();
    let mut buf = vec![0; MAX_CHUNK];
    let (mut sent, mut in_flight) = (0, 0usize);
    let acked = |event, in_flight: &mut usize| match event {
        // Um zero renovaria o prazo sem liberar nada.
        Event::Message(Message::Ack { frames }) if frames > 0 => {
            *in_flight = in_flight
                .checked_sub(frames as usize)
                .ok_or_else(|| Error::Protocol("confirmação a mais".into()))?;
            Ok(())
        }
        event => refused(event),
    };
    for (path, info) in paths.iter().zip(files) {
        // Um aberto por vez: mil arquivos abertos passariam do limite do sistema.
        let mut file = File::open(path)?;
        let mut left = info.size;
        while left > 0 {
            request.check()?;
            while let Some(event) = request.try_next() {
                request.check()?;
                acked(event, &mut in_flight)?;
            }
            while in_flight >= WINDOW {
                acked(request.next(Instant::now() + REPLY)?, &mut in_flight)?;
            }
            let want = left.min(MAX_CHUNK as u64) as usize;
            let n = match file.read(&mut buf[..want]) {
                Ok(0) => return Err(Error::Protocol(format!("{} diminuiu durante o envio", info.name))),
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            };
            request.send_data(&buf[..n])?;
            in_flight += 1;
            left -= n as u64;
            sent += n as u64;
            progress(sent, total);
        }
    }
    loop {
        match request.next(Instant::now() + PERSON_TIMEOUT)? {
            Event::Message(Message::Done) => return Ok(()),
            event => acked(event, &mut in_flight)?,
        }
    }
}

// -------------------------------------------------------------- receber

/// Atende uma oferta do começo ao fim, com as perguntas e avisos ao `handler`.
pub(crate) fn receive(request: &Request, peer: &Peer, offer: &Incoming, handler: &dyn Handler) {
    let mut saved = Vec::new();
    let result = match handler.offer(peer, offer) {
        Ok(dir) => accept(request, peer, offer, handler, &dir, &mut saved),
        Err(reason) => Err(Error::Refused(reason)),
    };
    let answer = match &result {
        Ok(()) => Some(Message::Done),
        Err(Error::Refused(reason)) => Some(Message::Refuse { reason: *reason }),
        Err(Error::Io(e)) if e.kind() == ErrorKind::StorageFull => Some(Message::Refuse { reason: Reason::NoSpace }),
        Err(Error::Io(_) | Error::Protocol(_)) => Some(Message::Refuse { reason: Reason::Other }),
        // Cancelado, vencido ou desligado: o outro lado já sabe.
        Err(_) => None,
    };
    if let Some(answer) = answer {
        let _ = request.send(&answer);
    }
    handler.finished(peer, offer, &saved, &result);
}

fn accept(
    request: &Request,
    peer: &Peer,
    offer: &Incoming,
    handler: &dyn Handler,
    dir: &Path,
    saved: &mut Vec<PathBuf>,
) -> Result<()> {
    // Pode ter sido cancelado enquanto a pessoa decidia.
    request.check()?;
    fs::create_dir_all(dir)?;
    remove_leftovers(dir);
    if !fits(dir, offer.total)? {
        return Err(Error::Refused(Reason::NoSpace));
    }
    request.send(&Message::Accept)?;
    let (mut done, mut pending) = (0, 0);
    for info in &offer.files {
        // Nome aleatório: nenhum arquivo enviado antes consegue ocupá-lo.
        let partial = dir.join(format!(".{}.parcial", to_hex(&random::<8>()?)));
        let file = OpenOptions::new().write(true).create_new(true).open(&partial)?;
        let copied = copy(request, file, info.size, &mut pending, |n| {
            done += n;
            handler.progress(peer, offer, done);
        });
        let published = copied.and_then(|()| {
            let target = reserve(dir, &info.name)?;
            // Troca o arquivo vazio que reservou o nome.
            fs::rename(&partial, &target).inspect_err(|_| drop(fs::remove_file(&target)))?;
            Ok(target)
        });
        match published {
            Ok(target) => saved.push(target),
            Err(e) => {
                let _ = fs::remove_file(&partial);
                return Err(e);
            }
        }
    }
    Ok(())
}

fn copy(
    request: &Request,
    mut file: File,
    size: u64,
    pending: &mut usize,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let mut left = size;
    while left > 0 {
        let data = match request.next(Instant::now() + REPLY)? {
            Event::Data(data) => data,
            Event::Message(_) => return Err(Error::Protocol("esperava dados".into())),
        };
        let n = data.len() as u64;
        if n > left {
            return Err(Error::Protocol("vieram mais dados do que o anunciado".into()));
        }
        file.write_all(&data)?;
        left -= n;
        progress(n);
        *pending += 1;
        if *pending >= ACK_EVERY {
            request.send(&Message::Ack { frames: *pending as u32 })?;
            *pending = 0;
        }
    }
    Ok(())
}

/// Apaga incompletos de um processo que morreu no meio: só os nomes que este
/// módulo cria, parados há mais de um dia.
fn remove_leftovers(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let ours = name
            .to_str()
            .and_then(|n| n.strip_prefix('.')?.strip_suffix(".parcial"))
            .is_some_and(|n| n.len() == 16 && n.bytes().all(|b| b.is_ascii_hexdigit()));
        let old = || {
            let modified = entry.metadata().ok().filter(|m| m.is_file())?.modified().ok()?;
            modified.elapsed().ok().map(|age| age.as_secs() > 24 * 3600)
        };
        if ours && old() == Some(true) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Reserva em `dir` um nome livre: `foto.jpg`, `foto (1).jpg`...
fn reserve(dir: &Path, name: &str) -> Result<PathBuf> {
    let (stem, ext) = names::split_extension(name);
    for n in 0..10_000 {
        let suffix = if n == 0 { String::new() } else { format!(" ({n})") };
        let path = dir.join(format!("{stem}{suffix}{ext}"));
        // create_new: falha se já existir, mesmo que seja um link.
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::Protocol("nomes demais iguais na pasta".into()))
}

/// Os arquivos cabem no disco, com folga.
#[cfg(unix)]
fn fits(dir: &Path, total: u64) -> Result<bool> {
    let s = rustix::fs::statvfs(dir).map_err(std::io::Error::from)?;
    Ok(s.f_bavail.saturating_mul(s.f_frsize) >= total.saturating_add(DISK_MARGIN))
}

/// Fora do Unix a falta de espaço só aparece ao gravar (o parcial é apagado).
#[cfg(not(unix))]
fn fits(_: &Path, _: u64) -> Result<bool> {
    Ok(true)
}
