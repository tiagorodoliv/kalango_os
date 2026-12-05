//! Num Lock lembrado entre os boots, como no Windows.
//!
//! O labwc só liga o Num Lock ao iniciar se o `rc.xml` pedir
//! (`<keyboard><numlock>on</numlock>`); sem isso ele sempre começava
//! desligado. A área de trabalho acompanha o LED do teclado
//! (`/sys/class/leds/*::numlock`, legível por todos), grava o último estado em
//! `~/.config/kalango/teclado.conf` e o põe no `rc.xml` do usuário (próximo
//! login) e na pasta pública da tela de login (`login_look`), que liga o Num
//! Lock da conta escolhida antes da senha/PIN.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use slint::{Timer, TimerMode};

use crate::shell::session::Mode;

/// Arquivo da pessoa (`numlock=on|off`).
fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("kalango/teclado.conf"))
}

/// Valor de `numlock=` num texto `chave=valor`.
pub fn parse(text: &str) -> Option<bool> {
    text.lines().find_map(|l| match l.split_once('=')? {
        (k, v) if k.trim() == "numlock" => match v.trim() {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        },
        _ => None,
    })
}

/// Estado do LED do Num Lock (algum teclado com ele aceso). `None` = nenhum
/// teclado com LED de Num Lock.
pub fn led() -> Option<bool> {
    let mut found = None;
    for entry in fs::read_dir("/sys/class/leds").ok()?.flatten() {
        if !entry.file_name().to_string_lossy().ends_with("::numlock") {
            continue;
        }
        let on = fs::read_to_string(entry.path().join("brightness")).ok()?.trim() != "0";
        if on {
            return Some(true);
        }
        found = Some(false);
    }
    found
}

fn save(on: bool) {
    let text = format!("numlock={}\n", if on { "on" } else { "off" });
    if let Some(path) = config_path() {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(path, &text);
    }
    crate::shell::login_look::publish_extra("teclado", &text);
}

/// Liga o acompanhamento (só a área de trabalho). O timer precisa ficar vivo.
pub fn install(mode: Mode) -> Option<Timer> {
    if mode != Mode::Desktop || !crate::shell::session::is_native() {
        return None;
    }
    let mut saved = config_path().and_then(|p| fs::read_to_string(p).ok()).and_then(|t| parse(&t));
    if let Some(on) = saved {
        crate::shell::labwc::set_numlock(Some(on));
        save(on);
    }
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        let Some(now) = led() else { return };
        if saved != Some(now) {
            saved = Some(now);
            save(now);
            crate::shell::labwc::set_numlock(Some(now));
        }
    });
    Some(timer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_o_arquivo() {
        assert_eq!(parse("numlock=on\n"), Some(true));
        assert_eq!(parse("# x\nnumlock = off\n"), Some(false));
        assert_eq!(parse("numlock=talvez\n"), None);
        assert_eq!(parse(""), None);
    }
}
