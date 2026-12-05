//! Assistente de encaixe, como o Snap Assist do Windows 11: encaixou uma
//! janela numa metade da tela, as outras janelas abertas aparecem na metade
//! livre e a escolhida vai para lá.
//!
//! Quem avisa do encaixe:
//! - arrastando: o labwc do KalangOS (`distro/labwc/kalango-snap-hook.patch`)
//!   roda o `$LABWC_SNAP_HOOK` (= `kalango-shell --encaixe`, do
//!   `kalango-session`) com o lado (`left`, `right`, `up`, `down`, ou o nome da
//!   região) e o monitor;
//! - pelo teclado: Super+←/→ no `rc.xml` encaixam e rodam o mesmo comando.
//!
//! O pedido vai para o processo do Alt+Tab ([`crate::shell::switcher`]), que já
//! acompanha as janelas e mostra o painel por cima de tudo. Escolhida a janela,
//! ele a põe em foco e manda pelo `wtype` uma tecla que só o assistente usa
//! ([`Side::key`]); no `rc.xml` essa tecla encaixa a janela em foco no lado
//! livre (`SnapToEdge`). O labwc aceita atalhos vindos de teclado virtual.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::shell::toplevels::{Tracker, Window};

/// Lado livre da tela, onde o assistente mostra as janelas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    /// Lado livre a partir de onde a janela foi encaixada: o lado do labwc
    /// (`left`, `right`, `up`, `down`) ou o nome da região do `rc.xml`
    /// (`esquerda`, `direita`). Quartos e maximizar não têm assistente.
    pub fn free_from_snapped(snapped: &str) -> Option<Side> {
        match snapped {
            "left" | "esquerda" => Some(Side::Right),
            "right" | "direita" => Some(Side::Left),
            "up" => Some(Side::Bottom),
            "down" => Some(Side::Top),
            _ => None,
        }
    }

    /// Palavra do pedido pelo socket (`encaixe <palavra>`).
    pub fn word(self) -> &'static str {
        match self {
            Side::Left => "esquerda",
            Side::Right => "direita",
            Side::Top => "cima",
            Side::Bottom => "baixo",
        }
    }

    pub fn parse(word: &str) -> Option<Side> {
        match word {
            "esquerda" => Some(Side::Left),
            "direita" => Some(Side::Right),
            "cima" => Some(Side::Top),
            "baixo" => Some(Side::Bottom),
            _ => None,
        }
    }

    /// Valor de `Switcher.assist-side` na tela (0 = Alt+Tab).
    pub fn ui(self) -> i32 {
        match self {
            Side::Left => 1,
            Side::Right => 2,
            Side::Top => 3,
            Side::Bottom => 4,
        }
    }

    /// Tecla que encaixa a janela em foco neste lado (atalho do `rc.xml`,
    /// mandada só pelo assistente).
    pub fn key(self) -> &'static str {
        match self {
            Side::Left => "XF86Launch5",
            Side::Right => "XF86Launch6",
            Side::Top => "XF86Launch7",
            Side::Bottom => "XF86Launch8",
        }
    }
}

/// Lado livre dos argumentos `--encaixe <lado> [monitor]`.
pub fn side_from_args(args: &[String]) -> Option<Side> {
    let at = args.iter().position(|a| a == "--encaixe")?;
    Side::free_from_snapped(args.get(at + 1)?)
}

/// Janelas que o assistente oferece: todas menos a que acabou de ser
/// encaixada (a em foco) e as de tela cheia. Na ordem de uso.
pub fn candidates(windows: &[Window]) -> Vec<Window> {
    windows.iter().filter(|w| !w.active && !w.fullscreen).cloned().collect()
}

/// Põe a janela `id` em foco e, quando o labwc confirmar, manda a tecla que a
/// encaixa em `side` (numa thread: espera até 1 s pelo foco).
pub fn snap_window(tracker: Tracker, id: u32, side: Side) {
    std::thread::spawn(move || {
        tracker.activate(id);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(1) {
            if tracker.windows().iter().any(|w| w.id == id && w.active) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // Sem a janela em foco a tecla encaixaria outra: melhor não fazer nada.
        if !tracker.windows().iter().any(|w| w.id == id && w.active) {
            eprintln!("kalango-shell: encaixe: a janela escolhida não ficou em foco");
            return;
        }
        let status = Command::new("wtype")
            .args(["-k", side.key()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status();
        match status {
            Ok(s) if s.success() => {}
            other => eprintln!("kalango-shell: encaixe: falha ao rodar o wtype ({other:?})"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: u32, active: bool, fullscreen: bool) -> Window {
        Window { id, app_id: format!("app{id}"), active, fullscreen, ..Window::default() }
    }

    #[test]
    fn lado_livre() {
        assert_eq!(Side::free_from_snapped("left"), Some(Side::Right));
        assert_eq!(Side::free_from_snapped("direita"), Some(Side::Left));
        assert_eq!(Side::free_from_snapped("down"), Some(Side::Top));
        assert_eq!(Side::free_from_snapped("sup-esquerda"), None);
        assert_eq!(Side::free_from_snapped("center"), None);
        for s in [Side::Left, Side::Right, Side::Top, Side::Bottom] {
            assert_eq!(Side::parse(s.word()), Some(s));
        }
    }

    #[test]
    fn argumentos() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(side_from_args(&a(&["kalango-shell", "--encaixe", "left", "HDMI-A-1"])), Some(Side::Right));
        assert_eq!(side_from_args(&a(&["kalango-shell", "--encaixe", "right"])), Some(Side::Left));
        assert_eq!(side_from_args(&a(&["kalango-shell", "--encaixe"])), None);
        assert_eq!(side_from_args(&a(&["kalango-shell", "--alternar"])), None);
    }

    #[test]
    fn candidatas_sem_a_encaixada_e_tela_cheia() {
        let ids: Vec<u32> = candidates(&[w(1, true, false), w(2, false, false), w(3, false, true), w(4, false, false)])
            .iter()
            .map(|w| w.id)
            .collect();
        assert_eq!(ids, vec![2, 4]);
    }
}
