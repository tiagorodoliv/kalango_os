//! Convite de pareamento: o conteúdo do QR code mostrado pelo computador.
//!
//! É um link para [`PAGE`] com os dados depois do `#`, parte que o navegador
//! não manda ao servidor. Com o app instalado, o link abre o app; sem ele, a
//! página explica como instalar.
//!
//! O convite prova os dois lados sem comparar números: a chave pública diz ao
//! celular quem é o computador certo, e o segredo de uso único diz ao
//! computador que o celular leu a tela dele. Quem fotografar o QR pode usá-lo,
//! por isso ele vence rápido e vale uma vez (controle de quem o emitiu).

use std::net::IpAddr;

use crate::identity::KEY_LEN;
use crate::{to_hex, Error, Result};

/// Página que o QR abre em um celular sem o app.
pub const PAGE: &str = "https://kalangos.org/conectar";
/// Tamanho do segredo de uso único, em bytes.
pub const SECRET_LEN: usize = 16;
/// Maior convite aceito, em bytes (cabe com folga em um QR legível).
const MAX_LEN: usize = 1024;
/// Endereços por convite: um computador comum tem de 1 a 4.
const MAX_ADDRESSES: usize = 8;

/// Dados do convite.
#[derive(Clone, PartialEq, Eq)]
pub struct Invite {
    /// Chave pública de quem convida.
    pub key: [u8; KEY_LEN],
    /// Segredo de uso único.
    pub secret: [u8; SECRET_LEN],
    /// Onde ligar, por ordem de preferência.
    pub addresses: Vec<IpAddr>,
    pub port: u16,
    /// Nome do computador, só para mostrar.
    pub name: String,
    /// Nome do Wi-Fi do computador ("" = no cabo), para orientar quem está em
    /// outra rede.
    pub network: String,
}

/// Sem o segredo: um convite impresso por engano num log não vaza nada.
impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invite").field("name", &self.name).field("port", &self.port).finish_non_exhaustive()
    }
}

/// Segredo novo para um convite.
pub fn new_secret() -> Result<[u8; SECRET_LEN]> {
    crate::random()
}

impl Invite {
    /// Texto para o QR code.
    pub fn to_url(&self) -> String {
        let addresses: Vec<String> = self.addresses.iter().take(MAX_ADDRESSES).map(IpAddr::to_string).collect();
        format!(
            "{PAGE}#v=1&k={}&s={}&p={}&a={}&n={}&w={}",
            to_hex(&self.key),
            to_hex(&self.secret),
            self.port,
            addresses.join(","),
            encode(&self.name),
            encode(&self.network),
        )
    }

    /// Lê o texto de um QR code; qualquer outra coisa é recusada.
    pub fn parse(url: &str) -> Result<Self> {
        Self::fields(url).ok_or_else(|| Error::Protocol("este código não é um convite do KalangOS".into()))
    }

    fn fields(url: &str) -> Option<Self> {
        if url.len() > MAX_LEN {
            return None;
        }
        let data = url.strip_prefix(PAGE)?.strip_prefix('#')?;
        // Campo repetido vale o primeiro; desconhecido é ignorado, para uma
        // versão futura poder acrescentar dados.
        let get = |key: &str| data.split('&').filter_map(|f| f.split_once('=')).find(|(k, _)| *k == key).map(|(_, v)| v);
        if get("v")? != "1" {
            return None;
        }
        let addresses: Vec<IpAddr> =
            get("a")?.split(',').take(MAX_ADDRESSES).map(|a| a.parse().ok()).collect::<Option<_>>()?;
        Some(Self {
            key: from_hex(get("k")?)?,
            secret: from_hex(get("s")?)?,
            addresses,
            port: get("p")?.parse().ok().filter(|p| *p != 0)?,
            name: decode(get("n").unwrap_or_default())?,
            network: decode(get("w").unwrap_or_default())?,
        })
    }
}

fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let bytes = text.as_bytes();
    if bytes.len() != N * 2 {
        return None;
    }
    let mut out = [0; N];
    for (o, pair) in out.iter_mut().zip(bytes.as_chunks().0) {
        *o = hex_byte(pair)?;
    }
    Some(out)
}

fn hex_byte(pair: &[u8; 2]) -> Option<u8> {
    let digit = |b: u8| (b as char).to_digit(16);
    Some((digit(pair[0])? * 16 + digit(pair[1])?) as u8)
}

/// Codificação de URL (`%XX`) de tudo que não é letra ASCII, número, `-` ou `.`.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'.' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Desfaz [`encode`], sem caracteres que enganam (o texto vai para a tela).
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(hex_byte(bytes[i + 1..].first_chunk()?)?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(crate::names::visible(&String::from_utf8(out).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Invite {
        Invite {
            key: [0xab; 32],
            secret: [0x01; 16],
            addresses: vec!["192.168.1.135".parse().unwrap(), "fd28:9f4a::9c8".parse().unwrap()],
            port: 28740,
            name: "PC da Conceição & cia #1".into(),
            network: "Casa 5G=100%".into(),
        }
    }

    #[test]
    fn vai_e_volta() {
        let url = sample().to_url();
        assert!(url.starts_with("https://kalangos.org/conectar#v=1&"));
        assert!(url.is_ascii() && url.len() < 300, "{} bytes", url.len());
        assert_eq!(Invite::parse(&url).unwrap(), sample());
    }

    #[test]
    fn campo_novo_e_ignorado_e_o_segredo_nao_vai_para_o_log() {
        assert_eq!(Invite::parse(&(sample().to_url() + "&z=9")).unwrap(), sample());
        assert!(!format!("{:?}", sample()).contains("1, 1"));
    }

    #[test]
    fn recusa_o_que_nao_e_convite() {
        let url = sample().to_url();
        for bad in [
            String::new(),
            "https://exemplo.com/conectar#v=1".into(),
            url.replace("kalangos.org/conectar#", "kalangos.org/conectar.exemplo.com#"),
            url.replace("v=1", "v=2"),
            url.replace("p=28740", "p=0"),
            url.replace("p=28740", "p=70000"),
            url.replace("192.168.1.135", "exemplo.com"),
            url.replace("k=ab", "k="),
            url.replace("k=ab", "k=é"),
            url.replace("s=01", "s=+1"),
            url.clone() + "%4",
            url.replace("&n=", "&n=%FF"),
            url.clone() + &"x".repeat(2000),
        ] {
            assert!(Invite::parse(&bad).is_err(), "aceitou {bad}");
        }
    }
}
