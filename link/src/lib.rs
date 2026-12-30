//! Ligação do KalangOS com celulares (Android, iOS) e computadores (Windows).
//!
//! Esta biblioteca é a parte comum a todas as plataformas: o computador a usa
//! direto e os apps a usam por FFI, então a segurança é escrita uma vez só.
//! Camadas, de baixo para cima:
//! - [`identity`]: a chave de cada aparelho;
//! - [`channel`]: conexão TCP cifrada e autenticada (Noise XX);
//! - [`message`]: as mensagens trocadas;
//! - [`invite`]: o convite do QR code;
//! - [`pairing`]: o segredo do QR ou o código de 6 números;
//! - [`peers`]: os aparelhos já pareados;
//! - [`names`]: limpeza dos nomes que vêm de fora;
//! - [`session`]: pedidos simultâneos, nos dois sentidos, numa conexão;
//! - [`transfer`]: envio e recebimento de arquivos;
//! - [`node`]: junta tudo (atender, ligar e parear).
//!
//! Achar os aparelhos na rede (mDNS) fica fora, porque cada sistema tem a sua
//! API (Avahi, NsdManager, Bonjour). O desenho completo e os limites de cada
//! plataforma estão em `docs/dispositivos.md`.

pub mod channel;
pub mod identity;
pub mod invite;
pub mod message;
pub mod names;
pub mod node;
pub mod pairing;
pub mod peers;
#[cfg(unix)]
pub mod screen;
pub mod session;
pub mod transfer;

/// Porta TCP em que cada aparelho atende.
pub const PORT: u16 = 28740;
/// Tipo do serviço anunciado por mDNS.
pub const SERVICE: &str = "_kalango._tcp";

/// Erro de qualquer camada, já com um texto para o log.
#[derive(Debug)]
pub enum Error {
    /// Rede ou disco.
    Io(std::io::Error),
    /// Falha do canal cifrado (chave errada, dado adulterado).
    Crypto(snow::Error),
    /// O outro lado mandou algo fora do protocolo.
    Protocol(String),
    /// O outro lado não reconhece este aparelho, ou este não reconhece o outro.
    NotPaired,
    /// Recusado, por este lado ou pelo outro.
    Refused(message::Reason),
    /// Alguém cancelou no meio.
    Cancelled,
    /// O prazo acabou.
    Timeout,
    /// A conexão foi encerrada.
    Closed,
}

/// Resultado das funções desta biblioteca.
pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "rede ou disco: {e}"),
            Error::Crypto(e) => write!(f, "canal cifrado: {e}"),
            Error::Protocol(e) => write!(f, "protocolo: {e}"),
            Error::NotPaired => f.write_str("os aparelhos não estão pareados"),
            Error::Refused(reason) => write!(f, "recusado: {reason:?}"),
            Error::Cancelled => f.write_str("cancelado"),
            Error::Timeout => f.write_str("sem resposta a tempo"),
            Error::Closed => f.write_str("conexão encerrada"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<snow::Error> for Error {
    fn from(e: snow::Error) -> Self {
        Error::Crypto(e)
    }
}

/// Bytes em hexadecimal minúsculo.
pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Bytes aleatórios do sistema operacional.
pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0; N];
    getrandom::fill(&mut out).map_err(|e| Error::Protocol(format!("sem números aleatórios: {e}")))?;
    Ok(out)
}

/// Segundos desde 1970.
pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Trava que continua valendo se outra thread falhou com ela na mão: os dados
/// protegidos aqui nunca ficam pela metade.
pub(crate) fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
