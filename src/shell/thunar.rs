//! Ação "Definir como papel de parede" no botão direito das imagens do Thunar.
//!
//! O "Set as wallpaper" do próprio Thunar (plugin `thunar-wallpaper-plugin`)
//! só sabe falar com o Xfce, o GNOME e poucos outros: no labwc ele só
//! reclama no log. A ISO esconde esse plugin (hook `0150`) e a área de
//! trabalho põe no `~/.config/Thunar/uca.xml` (as "ações personalizadas" do
//! Thunar) uma ação que chama `kalango-shell --papel-de-parede`. Sem o
//! arquivo, parte do `/etc/xdg/Thunar/uca.xml` (o padrão do Debian); as ações
//! que a pessoa já tem ficam como estão.
//!
//! "Abrir terminal aqui" (a ação padrão do Debian) chama
//! `exo-open --launch TerminalEmulator`, que no Xfce 4.20 precisa do pacote
//! `xfce4-helpers` e, sem ele, falha calada. O shell troca esse comando pelo
//! foot ([`TERMINAL_COMMAND`]); ações que a pessoa mudou ficam como estão.
//!
//! "Enviar para um aparelho" chama `kalango-shell --enviar`
//! ([`crate::shell::devices`]).

use std::fs;
use std::path::PathBuf;

use crate::common::i18n::tr;

/// Identificador da ação no `uca.xml` (para não repetir).
const UNIQUE_ID: &str = "kalango-papel-de-parede";

/// Identificador da ação "Enviar para um aparelho" (Dispositivos).
const SEND_ID: &str = "kalango-enviar-aparelho";

/// Comando do "Abrir terminal aqui" no padrão do Debian (não funciona aqui).
const EXO_TERMINAL: &str = "exo-open --working-directory %f --launch TerminalEmulator";

/// O mesmo com o terminal do KalangOS (Ptyxis com abas; sem ele, o foot).
pub const TERMINAL_COMMAND: &str = "kalango-terminal -D %f";

/// Versão anterior (só o foot), trocada pela de cima.
const FOOT_TERMINAL: &str = "foot -D %f";

/// `uca.xml` com o "Abrir terminal aqui" no foot (e o nome no idioma), ou
/// `None` se não há a ação do exo-open.
pub fn with_foot_terminal(xml: &str) -> Option<String> {
    let new = format!("<command>{TERMINAL_COMMAND}</command>");
    let Some(old) = [EXO_TERMINAL, FOOT_TERMINAL]
        .iter()
        .map(|c| format!("<command>{c}</command>"))
        .find(|old| xml.contains(old.as_str()))
    else {
        return None;
    };
    let xml = xml.replace(&old, &new);
    Some(xml.replace(
        "<name>Open Terminal Here</name>",
        &format!("<name>{}</name>", tr("Open Terminal Here", "Abrir terminal aqui")),
    ))
}

/// XML da ação, no idioma da sessão.
fn action_xml() -> String {
    format!(
        "<action>\n\t<icon>preferences-desktop-wallpaper</icon>\n\t<name>{}</name>\n\t<submenu></submenu>\n\
         \t<unique-id>{UNIQUE_ID}</unique-id>\n\t<command>kalango-shell --papel-de-parede %f</command>\n\
         \t<description>{}</description>\n\t<range>*</range>\n\
         \t<patterns>*.jpg;*.jpeg;*.png;*.JPG;*.JPEG;*.PNG</patterns>\n\t<image-files/>\n</action>\n",
        tr("Set as wallpaper", "Definir como papel de parede"),
        tr("Use this image as the desktop background", "Usar esta imagem como fundo da área de trabalho"),
    )
}

/// XML da ação "Enviar para um aparelho" (arquivos de qualquer tipo).
fn send_action_xml() -> String {
    format!(
        "<action>\n\t<icon>phone</icon>\n\t<name>{}</name>\n\t<submenu></submenu>\n\
         \t<unique-id>{SEND_ID}</unique-id>\n\t<command>kalango-shell --enviar %F</command>\n\
         \t<description>{}</description>\n\t<range>*</range>\n\t<patterns>*</patterns>\n\
         \t<audio-files/>\n\t<image-files/>\n\t<other-files/>\n\t<text-files/>\n\t<video-files/>\n</action>\n",
        tr("Send to a device", "Enviar para um aparelho"),
        tr("Send to your phone or another computer", "Mandar para o seu celular ou outro computador"),
    )
}

/// `uca.xml` com a ação `id` acrescentada antes de `</actions>`, ou `None` se
/// ela já está lá (ou o arquivo não tem a lista de ações).
pub fn with_action(xml: &str, id: &str, action: &str) -> Option<String> {
    if xml.contains(id) {
        return None;
    }
    let at = xml.rfind("</actions>")?;
    Some(format!("{}{}{}", &xml[..at], action, &xml[at..]))
}

fn user_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("Thunar/uca.xml"))
}

/// Garante as ações no `uca.xml` da pessoa e o terminal no foot (área de
/// trabalho, ao entrar).
pub fn ensure_actions() {
    let Some(path) = user_file() else { return };
    let xml = fs::read_to_string(&path)
        .or_else(|_| fs::read_to_string("/etc/xdg/Thunar/uca.xml"))
        .unwrap_or_else(|_| "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<actions>\n</actions>\n".into());
    let mut new = with_foot_terminal(&xml).unwrap_or_else(|| xml.clone());
    for (id, action) in [(UNIQUE_ID, action_xml()), (SEND_ID, send_action_xml())] {
        new = with_action(&new, id, &action).unwrap_or(new);
    }
    if new == xml {
        return;
    }
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Err(err) = fs::write(&path, new) {
        eprintln!("kalango-shell: Thunar uca.xml: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acrescenta_a_acao_uma_vez() {
        let xml = "<?xml version=\"1.0\"?>\n<actions>\n<action><name>Abrir terminal</name></action>\n</actions>\n";
        let a = action_xml();
        let novo = with_action(xml, UNIQUE_ID, &a).unwrap();
        assert!(novo.contains("Abrir terminal") && novo.contains(UNIQUE_ID));
        assert!(novo.trim_end().ends_with("</actions>"));
        assert_eq!(with_action(&novo, UNIQUE_ID, &a), None);
        assert_eq!(with_action("lixo", UNIQUE_ID, &a), None);
        // A de enviar entra junto, sem tirar a outra.
        let dois = with_action(&novo, SEND_ID, &send_action_xml()).unwrap();
        assert!(dois.contains(UNIQUE_ID) && dois.contains("--enviar %F"));
    }

    #[test]
    fn terminal_aqui_abre_no_foot() {
        let xml = "<actions>\n<action>\n\t<name>Open Terminal Here</name>\n\t\
                   <command>exo-open --working-directory %f --launch TerminalEmulator</command>\n</action>\n</actions>\n";
        let novo = with_foot_terminal(xml).unwrap();
        assert!(novo.contains("<command>kalango-terminal -D %f</command>") && !novo.contains("exo-open"));
        // Quem já tinha o "Abrir terminal aqui" no foot passa para o kalango-terminal.
        let foot = xml.replace("exo-open --working-directory %f --launch TerminalEmulator", "foot -D %f");
        assert!(with_foot_terminal(&foot).unwrap().contains("<command>kalango-terminal -D %f</command>"));
        // Já corrigido (ou mudado pela pessoa): não mexe.
        assert_eq!(with_foot_terminal(&novo), None);
    }
}
