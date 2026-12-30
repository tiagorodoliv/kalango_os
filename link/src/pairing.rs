//! Pareamento: pelo segredo do QR code ou por um código de 6 números.
//!
//! **QR code** ([`crate::invite`]): quem lê confere a chave do computador e
//! prova que leu a tela dele mandando o segredo. Nada a comparar.
//!
//! **Código:** o Noise garante que ninguém lê a conversa, mas não que o outro
//! lado é o aparelho certo: alguém no meio poderia abrir uma conexão com cada
//! um. Aí os resumos das conexões ficam diferentes, e o código, que sai deles,
//! também. Só o resumo não basta: com 6 números, o invasor testaria conexões
//! até os códigos coincidirem. Por isso o código leva um número aleatório de
//! cada lado, e **quem atende promete o seu primeiro**:
//!
//! 1. quem atende manda o resumo do seu número (a promessa);
//! 2. quem ligou manda o seu número;
//! 3. quem atende revela o número e já mostra o código na tela.
//!
//! A ordem importa. Um invasor que liga para o computador só descobre o código
//! quando ele já está na tela, e são poucos por vez ([`crate::node`]). Um
//! invasor que atende o celular já prometeu antes de conhecer o número dele.
//! Nos dois casos sobra uma tentativa por código visto pela pessoa, com chance
//! de 1 em 1.000.000. Na ordem contrária (versão 1), o invasor desligava sem o
//! computador mostrar nada e tentava milhares de vezes por segundo.

use std::time::Instant;

use sha2::{Digest, Sha256};

use crate::channel::{Channel, PERSON_TIMEOUT};
use crate::message::{Message, Reason};
use crate::{random, Error, Result};

fn commitment(nonce: &[u8; 32]) -> [u8; 32] {
    Sha256::new().chain_update(b"kalango-link commit").chain_update(nonce).finalize().into()
}

fn code(hash: &[u8], caller: &[u8; 32], answerer: &[u8; 32]) -> String {
    let digest = Sha256::new()
        .chain_update(b"kalango-link code")
        .chain_update(hash)
        .chain_update(caller)
        .chain_update(answerer)
        .finalize();
    let mut first = [0; 8];
    first.copy_from_slice(&digest[..8]);
    format!("{:06}", u64::from_be_bytes(first) % 1_000_000)
}

/// Resposta que não é a esperada: recusa do outro lado ou erro.
fn unexpected<T>(message: Message) -> Result<T> {
    match message {
        Message::Refuse { reason } => Err(Error::Refused(reason)),
        _ => Err(Error::Protocol("mensagem fora de ordem no pareamento".into())),
    }
}

/// Compara segredos sem que o tempo gasto diga quantos bytes acertaram.
pub(crate) fn same_secret(a: &[u8], b: &[u8]) -> bool {
    Sha256::digest(a) == Sha256::digest(b)
}

/// Pareia mandando o segredo do QR. Quem chama já conferiu a chave do outro.
pub(crate) fn send_secret(channel: &mut Channel, secret: &[u8; 16], deadline: Instant) -> Result<()> {
    channel.send(&Message::PairSecret { secret: *secret })?;
    match channel.recv(deadline)? {
        Message::PairConfirm { ok: true } => Ok(()),
        m => unexpected(m),
    }
}

/// Pareia por código, pelo lado de quem ligou.
///
/// `confirm` recebe o código e devolve se a pessoa o conferiu nos dois
/// aparelhos. Só `Ok(())` autoriza guardar o outro como pareado. O app nunca
/// deve repetir isto sozinho: cada tentativa é uma chance para um invasor.
pub(crate) fn call(channel: &mut Channel, deadline: Instant, confirm: impl FnOnce(&str) -> bool) -> Result<()> {
    channel.send(&Message::PairCode)?;
    let promised = match channel.recv(deadline)? {
        Message::PairCommit { hash } => hash,
        m => return unexpected(m),
    };
    let mine = random()?;
    channel.send(&Message::PairNonce { nonce: mine })?;
    let theirs = match channel.recv(deadline)? {
        Message::PairReveal { nonce } => nonce,
        m => return unexpected(m),
    };
    if commitment(&theirs) != promised {
        return Err(Error::Protocol("o número revelado não é o prometido".into()));
    }
    let code = code(channel.handshake_hash(), &mine, &theirs);
    finish(channel, &code, confirm)
}

/// Pareia por código, pelo lado de quem atendeu (ver [`call`]).
///
/// `permit` é consultado logo antes de revelar o número: é onde se conta
/// quantos códigos já foram mostrados.
pub(crate) fn answer<G>(
    channel: &mut Channel,
    deadline: Instant,
    permit: impl FnOnce() -> std::result::Result<G, Reason>,
    confirm: impl FnOnce(&str) -> bool,
) -> Result<()> {
    let mine = random()?;
    channel.send(&Message::PairCommit { hash: commitment(&mine) })?;
    let theirs = match channel.recv(deadline)? {
        Message::PairNonce { nonce } => nonce,
        m => return unexpected(m),
    };
    let _permit = match permit() {
        Ok(p) => p,
        Err(reason) => {
            channel.send(&Message::Refuse { reason })?;
            return Err(Error::Refused(reason));
        }
    };
    let code = code(channel.handshake_hash(), &theirs, &mine);
    // Se o outro lado sumir aqui, o código é mostrado assim mesmo: calar
    // devolveria ao invasor as tentativas escondidas.
    let revealed = channel.send(&Message::PairReveal { nonce: mine });
    let done = finish(channel, &code, confirm);
    revealed.and(done)
}

fn finish(channel: &mut Channel, code: &str, confirm: impl FnOnce(&str) -> bool) -> Result<()> {
    let start = Instant::now();
    let ok = confirm(code);
    let late = start.elapsed() > PERSON_TIMEOUT;
    channel.send(&Message::PairConfirm { ok: ok && !late })?;
    if late {
        return Err(Error::Timeout);
    }
    if !ok {
        return Err(Error::Refused(Reason::Declined));
    }
    match channel.recv(start + PERSON_TIMEOUT)? {
        Message::PairConfirm { ok: true } => Ok(()),
        Message::PairConfirm { ok: false } => Err(Error::Refused(Reason::Declined)),
        m => unexpected(m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codigo_depende_de_tudo_e_tem_seis_numeros() {
        let base = code(b"conexao", &[1; 32], &[2; 32]);
        assert_eq!(base.len(), 6);
        assert!(base.bytes().all(|b| b.is_ascii_digit()));
        assert_ne!(base, code(b"outra", &[1; 32], &[2; 32]));
        assert_ne!(base, code(b"conexao", &[3; 32], &[2; 32]));
        assert_ne!(base, code(b"conexao", &[1; 32], &[3; 32]));
    }
}
