//! Identidade do aparelho: um par de chaves X25519 criado no primeiro uso.
//!
//! A chave pública é o que o outro aparelho guarda ao parear; a privada nunca
//! sai do arquivo `chave` (só o dono lê).

use std::io::ErrorKind;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::{channel, peers, to_hex, Error, Result};

/// Tamanho das chaves X25519, em bytes.
pub const KEY_LEN: usize = 32;

/// Par de chaves deste aparelho.
#[derive(Clone)]
pub struct Identity {
    private: [u8; KEY_LEN],
    public: [u8; KEY_LEN],
}

impl Identity {
    /// Cria um par de chaves novo, só na memória.
    pub fn generate() -> Result<Self> {
        let pair = snow::Builder::new(channel::params()).generate_keypair()?;
        let bad = |_| Error::Protocol("chave de tamanho errado".into());
        Ok(Self {
            private: pair.private.try_into().map_err(bad)?,
            public: pair.public.try_into().map_err(bad)?,
        })
    }

    /// Lê a identidade guardada em `dir`, ou cria e grava uma nova.
    pub fn load_or_create(dir: &Path) -> Result<Self> {
        // A trava evita que dois processos criem chaves diferentes ao mesmo tempo.
        let _lock = peers::lock_dir(dir)?;
        let path = dir.join("chave");
        match std::fs::read(&path) {
            Ok(bytes) if bytes.len() == KEY_LEN * 2 => {
                let mut id = Self { private: [0; KEY_LEN], public: [0; KEY_LEN] };
                id.private.copy_from_slice(&bytes[..KEY_LEN]);
                id.public.copy_from_slice(&bytes[KEY_LEN..]);
                Ok(id)
            }
            // Nunca troca a chave em silêncio: desfaria todos os pareamentos.
            Ok(_) => Err(Error::Protocol(format!("{} está danificado", path.display()))),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let id = Self::generate()?;
                peers::write_private(&path, &[id.private, id.public].concat())?;
                Ok(id)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Chave pública.
    pub fn public(&self) -> &[u8; KEY_LEN] {
        &self.public
    }

    pub(crate) fn private(&self) -> &[u8; KEY_LEN] {
        &self.private
    }

    /// Identificador curto deste aparelho (ver [`device_id`]).
    pub fn id(&self) -> String {
        device_id(&self.public)
    }
}

/// Identificador curto de uma chave pública, para listas e para o mDNS.
///
/// Serve só para reconhecer; quem autentica é a chave inteira.
pub fn device_id(public: &[u8; KEY_LEN]) -> String {
    to_hex(&Sha256::digest(public)[..8])
}
