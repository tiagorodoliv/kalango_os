//! Mensagens do protocolo (JSON dentro do canal cifrado).
//!
//! Campo novo entra com `#[serde(default)]`; pedido novo é respondido com
//! [`Message::Unsupported`] por quem não o conhece. Assim um app antigo
//! continua falando com um sistema atualizado.

use serde::{Deserialize, Serialize};

/// Tipo do aparelho (define o ícone).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeviceKind {
    Desktop,
    Phone,
    Tablet,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Sistema do aparelho (define o que a interface explica).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Platform {
    Kalangos,
    Android,
    Ios,
    Windows,
    #[default]
    #[serde(other)]
    Unknown,
}

/// O que a conexão veio fazer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Intent {
    /// Parear (única coisa permitida a um desconhecido).
    Pair,
    /// Usar um aparelho já pareado.
    Session,
}

/// Motivo de uma recusa.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// A pessoa disse não.
    Declined,
    /// Ninguém respondeu a tempo.
    Expired,
    /// A tela está bloqueada.
    Locked,
    /// Sem espaço no disco.
    NoSpace,
    /// Pedidos demais ao mesmo tempo.
    Busy,
    /// Arquivos demais ou grandes demais.
    TooMuch,
    /// A página de parear não está aberta, ou o convite não vale mais.
    NotPairing,
    /// A tela só é mostrada a aparelhos marcados como da própria pessoa.
    NotMine,
    /// Falha ao gravar ou outro motivo.
    #[serde(other)]
    Other,
}

/// Quem é o aparelho; vai na apresentação dos dois lados.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub name: String,
    #[serde(default)]
    pub kind: DeviceKind,
    #[serde(default)]
    pub platform: Platform,
    /// O que ele sabe fazer (ver [`FEATURES`]); a interface só oferece isso.
    #[serde(default)]
    pub features: Vec<String>,
}

/// O que esta versão da biblioteca sabe fazer.
pub const FEATURES: &[&str] = if cfg!(unix) { &["text", "files", "screen"] } else { &["text", "files"] };

/// Um arquivo oferecido.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub size: u64,
}

/// Mensagem de texto.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    /// Único por mensagem: reenviada depois de uma queda, não aparece duas
    /// vezes (quem guarda o histórico confere).
    pub id: String,
    pub body: String,
    /// Segundos desde 1970, no relógio de quem escreveu.
    pub time: u64,
}

/// Mensagens trocadas depois do aperto de mão.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
pub enum Message {
    /// Primeira mensagem de quem ligou.
    Hello { intent: Intent, about: About },
    /// Resposta de quem atendeu. A um desconhecido, fora do pareamento, `about`
    /// vai vazio.
    Welcome { paired: bool, about: About },

    /// Pareamento por QR: o segredo lido da tela do outro.
    PairSecret { secret: [u8; 16] },
    /// Pareamento por código: pedido de quem ligou.
    PairCode,
    /// Quem atendeu promete um número (manda só o resumo).
    PairCommit { hash: [u8; 32] },
    /// Número de quem ligou.
    PairNonce { nonce: [u8; 32] },
    /// O número prometido.
    PairReveal { nonce: [u8; 32] },
    /// A pessoa disse se os códigos são iguais (dos dois lados), ou o segredo
    /// do QR foi aceito.
    PairConfirm { ok: bool },

    Text(Text),
    /// Oferta de arquivos; os dados só vão depois do [`Message::Accept`].
    Offer { files: Vec<FileInfo> },
    Accept,
    Refuse { reason: Reason },
    /// `frames` pedaços foram gravados: pode mandar outros tantos.
    Ack { frames: u32 },
    /// Desiste do pedido.
    Cancel,
    /// Pedido concluído.
    Done,
    /// Pedido para ver (e controlar) a tela.
    Screen { control: bool },
    /// Aceito; `control` diz se os toques valem.
    ScreenAccept { control: bool },
    /// Tamanho das próximas imagens.
    ScreenSize { width: u32, height: u32 },
    /// Toque ou tecla de quem vê a tela.
    #[cfg(unix)]
    Input(crate::screen::Input),
    /// Sinal de vida.
    Ping,
    /// O pareamento foi desfeito do outro lado.
    Forget,
    /// Pedido que este aparelho não conhece.
    #[serde(other)]
    Unsupported,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mensagem_do_futuro_nao_quebra() {
        let m: Message = serde_json::from_str(r#"{"t":"holograma","x":{"y":[1,2]}}"#).unwrap();
        assert_eq!(m, Message::Unsupported);
        let m: Message = serde_json::from_str(r#"{"t":"refuse","reason":"eclipse","novo":1}"#).unwrap();
        assert_eq!(m, Message::Refuse { reason: Reason::Other });
    }
}
