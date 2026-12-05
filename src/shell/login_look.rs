//! Aparência de cada conta na tela de login, como no macOS: a tela de login
//! abre com a cor de destaque, o tema claro/escuro e o papel de parede de
//! quem está escolhido.
//!
//! A tela de login roda como `_greetd` e não lê a pasta das pessoas. A área
//! de trabalho publica uma cópia em [`DIR`] (`1733` como a dos PINs: cada
//! conta cria os próprios arquivos e ninguém lista a pasta): `<conta>.conf` (o
//! `aparencia.conf`) e `<conta>.jpg` (a imagem própria, se houver).
//!
//! Segurança: quem grava cria um arquivo novo (`create_new`, nunca segue link)
//! e o renomeia por cima do antigo; numa pasta com sticky bit não dá para
//! renomear por cima do arquivo de outra conta. A tela de login só aceita
//! arquivo comum, sem link, cujo dono é a própria conta: outra conta não
//! consegue mudar a tela de login de ninguém.

use std::fs;
use std::io::{Read, Write};
use std::path::Path;

/// Pasta pública (criada pelo postinst do pacote).
pub const DIR: &str = "/var/lib/kalango/aparencia-login";
/// Maior arquivo aceito (a imagem própria é reduzida para 2560×1440 em JPEG).
const MAX_BYTES: u64 = 12 * 1024 * 1024;

/// Nome de conta que pode virar nome de arquivo.
fn valid_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 64
        && !login.starts_with('.')
        && login.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Grava `bytes` em `dir/name` sem seguir links: arquivo novo e `rename`.
fn write_public(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = dir.join(format!(".{name}.{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o644).open(&tmp)?;
    f.write_all(bytes)?;
    drop(f);
    fs::rename(&tmp, dir.join(name)).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Publica `<conta>.<sufixo>` (outro dado da conta para a tela de login, como
/// o Num Lock).
pub fn publish_extra(suffix: &str, text: &str) {
    let dir = Path::new(DIR);
    let Ok(login) = std::env::var("USER") else { return };
    if valid_login(&login) && dir.is_dir() {
        let _ = write_public(dir, &format!("{login}.{suffix}"), text.as_bytes());
    }
}

/// Lê `<conta>.<sufixo>` publicado pela conta `login` (dono `uid`).
pub fn read_extra(login: &str, suffix: &str, uid: u32) -> Option<String> {
    if !valid_login(login) {
        return None;
    }
    let mut text = String::new();
    open_owned(Path::new(DIR), &format!("{login}.{suffix}"), uid)?.read_to_string(&mut text).ok()?;
    Some(text)
}

/// Publica a aparência de quem está usando (área de trabalho, ao entrar e a
/// cada mudança). `custom` = a imagem própria escolhida, se for o caso.
/// Sem a pasta (sistema antigo), não faz nada.
pub fn publish(conf: &str, custom: Option<&Path>) {
    publish_in(Path::new(DIR), conf, custom);
}

fn publish_in(dir: &Path, conf: &str, custom: Option<&Path>) {
    let Ok(login) = std::env::var("USER") else { return };
    if !valid_login(&login) || !dir.is_dir() {
        return;
    }
    if let Some(bytes) = custom.and_then(|p| fs::read(p).ok()).filter(|b| (b.len() as u64) <= MAX_BYTES) {
        if let Err(err) = write_public(dir, &format!("{login}.jpg"), &bytes) {
            eprintln!("kalango-shell: tela de login sem o papel de parede: {err}");
        }
    }
    if let Err(err) = write_public(dir, &format!("{login}.conf"), conf.as_bytes()) {
        eprintln!("kalango-shell: tela de login sem a aparência: {err}");
    }
}

/// Abre `dir/name` só se for arquivo comum (sem link) da conta `uid`.
fn open_owned(dir: &Path, name: &str, uid: u32) -> Option<fs::File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc_o_nofollow())
        .open(dir.join(name))
        .ok()?;
    let m = f.metadata().ok()?;
    (m.is_file() && m.uid() == uid && m.len() <= MAX_BYTES).then_some(f)
}

/// `O_NOFOLLOW` (Linux; o projeto não depende da crate libc).
const fn libc_o_nofollow() -> i32 {
    0o400000
}

/// `aparencia.conf` publicado pela conta `login` (dono `uid`).
pub fn read_conf(login: &str, uid: u32) -> Option<String> {
    read_conf_in(Path::new(DIR), login, uid)
}

fn read_conf_in(dir: &Path, login: &str, uid: u32) -> Option<String> {
    if !valid_login(login) {
        return None;
    }
    let mut text = String::new();
    open_owned(dir, &format!("{login}.conf"), uid)?.read_to_string(&mut text).ok()?;
    Some(text)
}

/// Imagem própria publicada pela conta (os bytes do JPEG).
pub fn custom_wallpaper(login: &str, uid: u32) -> Option<Vec<u8>> {
    if !valid_login(login) {
        return None;
    }
    let mut bytes = Vec::new();
    open_owned(Path::new(DIR), &format!("{login}.jpg"), uid)?.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn uid_of(p: &Path) -> u32 {
        fs::metadata(p).unwrap().uid()
    }

    #[test]
    fn nomes_de_conta() {
        assert!(valid_login("tiago"));
        assert!(valid_login("ana.souza_2"));
        assert!(!valid_login(""));
        assert!(!valid_login("../etc/passwd"));
        assert!(!valid_login(".oculto"));
    }

    #[test]
    fn publica_e_le_so_do_dono() {
        let dir = std::env::temp_dir().join(format!("kalango-login-look-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let login = std::env::var("USER").unwrap_or_else(|_| "teste".into());
        // SAFETY: teste de uma thread só para esta variável.
        unsafe { std::env::set_var("USER", &login) };
        publish_in(&dir, "destaque=roxo\n", None);
        publish_in(&dir, "destaque=verde\n", None);
        let uid = uid_of(&dir);
        assert_eq!(read_conf_in(&dir, &login, uid).as_deref(), Some("destaque=verde\n"));
        // Dono diferente: recusado.
        assert!(read_conf_in(&dir, &login, uid + 1).is_none());
        // Link: recusado (mesmo apontando para um arquivo da conta).
        fs::write(dir.join("alvo"), "destaque=rosa\n").unwrap();
        std::os::unix::fs::symlink(dir.join("alvo"), dir.join("outra.conf")).unwrap();
        assert!(read_conf_in(&dir, "outra", uid).is_none());
        // Sem arquivos temporários sobrando.
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        let _ = fs::remove_dir_all(&dir);
    }
}
