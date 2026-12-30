//! Conexão TCP cifrada: aperto de mão Noise XX e, depois, quadros cifrados.
//!
//! O XX troca as chaves públicas dos dois lados dentro do próprio aperto de
//! mão: no fim cada um sabe, com prova, a chave do outro. Se essa chave é de
//! um aparelho conhecido é assunto de [`crate::peers`].
//!
//! No fio: `u16` big-endian com o tamanho e o pacote Noise. Dentro do pacote:
//! tipo (1 byte), número do pedido (`u32` big-endian) e o conteúdo.
//!
//! Todo prazo aqui é **total** (um instante limite), nunca por leitura: quem
//! manda um byte de cada vez não segura a conexão.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::identity::{Identity, KEY_LEN};
use crate::{Error, Result};

/// Entra no cálculo das chaves: versões incompatíveis falham já no início.
const PROLOGUE: &[u8] = b"kalango-link/2";
/// Prazo de tudo que vem antes de o outro lado ser reconhecido.
pub const SHORT_TIMEOUT: Duration = Duration::from_secs(10);
/// Prazo para uma resposta que depende de alguém tocar na tela.
pub const PERSON_TIMEOUT: Duration = Duration::from_secs(120);
/// Escrita parada por tanto tempo = conexão perdida.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// Maior pacote Noise.
const MAX_PACKET: usize = 65535;
/// Tipo e número do pedido.
const HEADER: usize = 5;
/// Maior conteúdo por quadro (o Noise soma 16 bytes de autenticação).
pub const MAX_CHUNK: usize = MAX_PACKET - 16 - HEADER;
/// Maior mensagem de um desconhecido: cabe qualquer passo do pareamento.
pub const LIMIT_STRANGER: usize = 4 * 1024;
/// Maior mensagem de um aparelho pareado.
pub const LIMIT_PAIRED: usize = 512 * 1024;

const KIND_MESSAGE: u8 = 0;
const KIND_MESSAGE_PART: u8 = 1;
const KIND_DATA: u8 = 2;

/// Conjunto de algoritmos do canal.
pub(crate) fn params() -> snow::params::NoiseParams {
    "Noise_XX_25519_ChaChaPoly_SHA256".parse().expect("nome fixo e válido")
}

/// Conexão já cifrada com outro aparelho.
pub struct Channel {
    pub(crate) tx: Sender,
    pub(crate) rx: Receiver,
    remote: [u8; KEY_LEN],
    hash: Vec<u8>,
}

impl Channel {
    /// Aperto de mão de quem ligou.
    pub fn connect(stream: TcpStream, identity: &Identity, deadline: Instant) -> Result<Self> {
        Self::handshake(stream, identity, true, deadline)
    }

    /// Aperto de mão de quem atendeu.
    pub fn accept(stream: TcpStream, identity: &Identity, deadline: Instant) -> Result<Self> {
        Self::handshake(stream, identity, false, deadline)
    }

    fn handshake(mut stream: TcpStream, identity: &Identity, initiator: bool, deadline: Instant) -> Result<Self> {
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        let mut reader = PacketReader { stream: stream.try_clone()?, buf: vec![0; MAX_PACKET + 2], have: 0 };
        let builder = snow::Builder::new(params()).local_private_key(identity.private())?.prologue(PROLOGUE)?;
        let mut state = if initiator { builder.build_initiator()? } else { builder.build_responder()? };
        let mut buf = vec![0; MAX_PACKET];
        while !state.is_handshake_finished() {
            if state.is_my_turn() {
                let n = state.write_message(&[], &mut buf)?;
                write_packet(&mut stream, &buf[..n])?;
            } else {
                state.read_message(reader.read(deadline)?, &mut buf)?;
            }
        }
        let remote: [u8; KEY_LEN] = state
            .get_remote_static()
            .and_then(|k| k.try_into().ok())
            .ok_or_else(|| Error::Protocol("sem a chave do outro aparelho".into()))?;
        if remote == *identity.public() {
            return Err(Error::Protocol("o outro aparelho é este mesmo".into()));
        }
        let hash = state.get_handshake_hash().to_vec();
        let state = Arc::new(state.into_stateless_transport_mode()?);
        Ok(Self {
            tx: Sender { stream, state: state.clone(), nonce: 0, frame: Vec::new(), packet: buf },
            rx: Receiver { reader, state, nonce: 0, plain: vec![0; MAX_PACKET], partial: Vec::new() },
            remote,
            hash,
        })
    }

    /// Chave pública do outro lado, provada no aperto de mão.
    pub fn remote_key(&self) -> &[u8; KEY_LEN] {
        &self.remote
    }

    /// Resumo desta conexão: igual nos dois lados e diferente se houver
    /// alguém no meio. É a base do código do pareamento.
    pub fn handshake_hash(&self) -> &[u8] {
        &self.hash
    }

    /// Envia uma mensagem fora de qualquer pedido (apresentação, pareamento).
    pub fn send<T: Serialize>(&mut self, message: &T) -> Result<()> {
        self.tx.message(0, message)
    }

    /// Envia uma mensagem de um pedido, sem as regras da sessão (só testes).
    #[doc(hidden)]
    pub fn send_request<T: Serialize>(&mut self, id: u32, message: &T) -> Result<()> {
        self.tx.message(id, message)
    }

    /// Envia dados de um pedido, sem as regras da sessão (só testes).
    #[doc(hidden)]
    pub fn send_request_data(&mut self, id: u32, data: &[u8]) -> Result<()> {
        self.tx.data(id, data)
    }

    /// Espera uma mensagem fora de qualquer pedido, com o limite de tamanho
    /// de quem ainda não foi reconhecido.
    pub fn recv<T: DeserializeOwned>(&mut self, deadline: Instant) -> Result<T> {
        match self.rx.frame(deadline, LIMIT_STRANGER)? {
            Frame::Message(_, json) => parse(&json),
            Frame::Data(..) => Err(Error::Protocol("esperava uma mensagem".into())),
        }
    }
}

/// Lê o JSON de uma mensagem. O erro não repete o que veio: iria para o log.
pub(crate) fn parse<T: DeserializeOwned>(json: &[u8]) -> Result<T> {
    serde_json::from_slice(json).map_err(|_| Error::Protocol("mensagem inválida".into()))
}

/// Metade de envio.
pub(crate) struct Sender {
    stream: TcpStream,
    state: Arc<snow::StatelessTransportState>,
    nonce: u64,
    frame: Vec<u8>,
    packet: Vec<u8>,
}

impl Sender {
    fn frame(&mut self, kind: u8, id: u32, body: &[u8]) -> Result<()> {
        self.frame.clear();
        self.frame.push(kind);
        self.frame.extend_from_slice(&id.to_be_bytes());
        self.frame.extend_from_slice(body);
        let n = self.state.write_message(self.nonce, &self.frame, &mut self.packet)?;
        self.nonce += 1;
        write_packet(&mut self.stream, &self.packet[..n])
    }

    /// Envia uma mensagem (dividida em pedaços seguidos se for grande).
    pub fn message<T: Serialize>(&mut self, id: u32, message: &T) -> Result<()> {
        let json = serde_json::to_vec(message).map_err(|e| Error::Protocol(e.to_string()))?;
        if json.len() > LIMIT_PAIRED {
            return Err(Error::Protocol("mensagem grande demais".into()));
        }
        let mut chunks = json.chunks(MAX_CHUNK).peekable();
        while let Some(chunk) = chunks.next() {
            let kind = if chunks.peek().is_some() { KIND_MESSAGE_PART } else { KIND_MESSAGE };
            self.frame(kind, id, chunk)?;
        }
        Ok(())
    }

    /// Envia um pedaço de arquivo (de 1 a [`MAX_CHUNK`] bytes).
    pub fn data(&mut self, id: u32, data: &[u8]) -> Result<()> {
        self.frame(KIND_DATA, id, data)
    }

    /// Conexão, para poder encerrá-la de outra thread.
    pub fn stream(&self) -> Result<TcpStream> {
        Ok(self.stream.try_clone()?)
    }
}

/// O que chegou, com o número do pedido.
pub(crate) enum Frame {
    Message(u32, Vec<u8>),
    Data(u32, Vec<u8>),
}

/// Metade de recebimento.
pub(crate) struct Receiver {
    reader: PacketReader,
    state: Arc<snow::StatelessTransportState>,
    nonce: u64,
    plain: Vec<u8>,
    /// Pedaços da mensagem que ainda está chegando.
    partial: Vec<u8>,
}

impl Receiver {
    /// Espera o próximo quadro completo. Depois de [`Error::Timeout`] dá para
    /// chamar de novo: o que já chegou não se perde.
    pub fn frame(&mut self, deadline: Instant, limit: usize) -> Result<Frame> {
        loop {
            let packet = self.reader.read(deadline)?;
            let n = self.state.read_message(self.nonce, packet, &mut self.plain)?;
            self.nonce += 1;
            // Quadro vazio não faz nada avançar: serviria só para gastar CPU.
            if n <= HEADER {
                return Err(Error::Protocol("quadro vazio".into()));
            }
            let id = u32::from_be_bytes([self.plain[1], self.plain[2], self.plain[3], self.plain[4]]);
            let body = &self.plain[HEADER..n];
            match self.plain[0] {
                KIND_DATA if self.partial.is_empty() => return Ok(Frame::Data(id, body.to_vec())),
                kind @ (KIND_MESSAGE | KIND_MESSAGE_PART) => {
                    if self.partial.len() + body.len() > limit {
                        return Err(Error::Protocol("mensagem grande demais".into()));
                    }
                    self.partial.extend_from_slice(body);
                    if kind == KIND_MESSAGE {
                        return Ok(Frame::Message(id, std::mem::take(&mut self.partial)));
                    }
                }
                _ => return Err(Error::Protocol("quadro fora de ordem".into())),
            }
        }
    }
}

/// Lê pacotes inteiros guardando o pedaço que já chegou.
struct PacketReader {
    stream: TcpStream,
    buf: Vec<u8>,
    have: usize,
}

impl PacketReader {
    fn read(&mut self, deadline: Instant) -> Result<&[u8]> {
        loop {
            let need = if self.have < 2 { 2 } else { 2 + u16::from_be_bytes([self.buf[0], self.buf[1]]) as usize };
            if self.have >= 2 && self.have == need {
                self.have = 0;
                return Ok(&self.buf[2..need]);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Timeout);
            }
            self.stream.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
            match self.stream.read(&mut self.buf[self.have..need]) {
                Ok(0) => return Err(Error::Closed),
                Ok(n) => self.have += n,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

fn write_packet(stream: &mut TcpStream, packet: &[u8]) -> Result<()> {
    let len = u16::try_from(packet.len()).map_err(|_| Error::Protocol("pacote grande demais".into()))?;
    let mut out = Vec::with_capacity(packet.len() + 2);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(packet);
    // O prazo do socket é por escrita; este é do pacote inteiro.
    let deadline = Instant::now() + WRITE_TIMEOUT;
    let mut left = &out[..];
    while !left.is_empty() {
        if Instant::now() >= deadline {
            return Err(std::io::Error::from(ErrorKind::TimedOut).into());
        }
        match stream.write(left) {
            Ok(0) => return Err(Error::Closed),
            Ok(n) => left = &left[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
