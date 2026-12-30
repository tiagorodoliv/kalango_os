//! Aparelhos pareados, no arquivo `pareados.json` da pasta de dados.
//!
//! O arquivo é relido a cada consulta: um aparelho removido por outro processo
//! (as Configurações) perde o acesso, inclusive numa sessão já aberta
//! ([`crate::session`] confere de novo a cada poucos segundos).

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::identity::{device_id, KEY_LEN};
use crate::message::{DeviceKind, Platform};
use crate::{Error, Result};

/// Um aparelho pareado.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    /// Nome que ele disse ter ao parear.
    pub name: String,
    #[serde(default)]
    pub kind: DeviceKind,
    #[serde(default)]
    pub platform: Platform,
    /// Chave pública: é ela que o autentica.
    pub key: [u8; KEY_LEN],
    /// É da própria pessoa (os arquivos entram sem perguntar). Só ela decide
    /// isso, neste aparelho; o outro lado nunca informa.
    #[serde(default)]
    pub mine: bool,
    /// Quando foi pareado e visto pela última vez (segundos desde 1970).
    #[serde(default)]
    pub paired_at: u64,
    #[serde(default)]
    pub seen_at: u64,
    /// Último endereço, para tentar antes de procurar na rede.
    #[serde(default)]
    pub address: Option<IpAddr>,
}

impl Peer {
    /// Identificador curto (ver [`device_id`]).
    pub fn id(&self) -> String {
        device_id(&self.key)
    }
}

/// Lista gravada de aparelhos pareados.
#[derive(Clone)]
pub struct Peers {
    dir: PathBuf,
}

impl Peers {
    /// Usa a pasta de dados `dir`.
    pub fn new(dir: &Path) -> Self {
        Self { dir: dir.to_path_buf() }
    }

    /// Todos os aparelhos pareados.
    pub fn list(&self) -> Result<Vec<Peer>> {
        match fs::read(self.dir.join("pareados.json")) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| Error::Protocol(format!("pareados.json: {e}"))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    /// O aparelho dono da chave, se pareado.
    pub fn find(&self, key: &[u8; KEY_LEN]) -> Result<Option<Peer>> {
        Ok(self.list()?.into_iter().find(|p| p.key == *key))
    }

    /// O aparelho com o identificador, se pareado.
    pub fn get(&self, id: &str) -> Result<Option<Peer>> {
        Ok(self.list()?.into_iter().find(|p| p.id() == id))
    }

    /// Guarda um aparelho. Parear de novo troca os dados e mantém o `mine`.
    pub fn add(&self, mut peer: Peer) -> Result<()> {
        self.change(|list| {
            if let Some(old) = list.iter().find(|p| p.key == peer.key) {
                peer.mine |= old.mine;
            }
            list.retain(|p| p.key != peer.key);
            list.push(peer);
        })
    }

    /// Muda os dados de um aparelho; `false` se ele não está na lista.
    pub fn update(&self, id: &str, edit: impl FnOnce(&mut Peer)) -> Result<bool> {
        let mut found = false;
        self.change(|list| {
            if let Some(peer) = list.iter_mut().find(|p| p.id() == id) {
                edit(peer);
                found = true;
            }
        })?;
        Ok(found)
    }

    /// Desfaz o pareamento; `false` se não havia nenhum com esse `id`.
    ///
    /// Com o [`crate::node::Node`] em uso, prefira `Node::forget`, que também
    /// avisa o outro lado e encerra a sessão na hora.
    pub fn remove(&self, id: &str) -> Result<bool> {
        let mut found = false;
        self.change(|list| {
            let before = list.len();
            list.retain(|p| p.id() != id);
            found = list.len() != before;
        })?;
        Ok(found)
    }

    /// Lê, muda e regrava com trava entre processos e troca atômica.
    fn change(&self, edit: impl FnOnce(&mut Vec<Peer>)) -> Result<()> {
        let _lock = lock_dir(&self.dir)?;
        let mut list = self.list()?;
        edit(&mut list);
        let json = serde_json::to_vec_pretty(&list).map_err(|e| Error::Protocol(e.to_string()))?;
        write_private(&self.dir.join("pareados.json"), &json)
    }
}

/// Cria a pasta de dados (só o dono entra) e a trava até o valor ser descartado.
pub(crate) fn lock_dir(dir: &Path) -> Result<File> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    let lock = private_file(OpenOptions::new().write(true).create(true).truncate(false), &dir.join("trava"))?;
    lock.lock()?;
    Ok(lock)
}

/// Grava um arquivo que só o dono lê, sem deixá-lo pela metade se a energia
/// cair. Chamar com [`lock_dir`] na mão.
pub(crate) fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("novo");
    // Sobra de uma queda anterior.
    if let Err(e) = fs::remove_file(&tmp) {
        if e.kind() != ErrorKind::NotFound {
            return Err(e.into());
        }
    }
    let mut file = private_file(OpenOptions::new().write(true).create_new(true), &tmp)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn private_file(options: &mut OpenOptions, path: &Path) -> Result<File> {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    Ok(options.open(path)?)
}
