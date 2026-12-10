//! Mouse e touchpad (Configurações → Mouse e touchpad), como no Ubuntu.
//!
//! As escolhas ficam em `~/.config/kalango/mouse.conf` (`chave=valor`). As
//! Configurações só gravam o arquivo; a área de trabalho vê a mudança (1 s) e
//! põe o bloco `<libinput>` no `rc.xml` do usuário ([`apply`], pelo
//! `shell::labwc`), e o `labwc --reconfigure` aplica nos aparelhos ligados.
//!
//! Só vai para o `rc.xml` o que a pessoa mudou: sem arquivo, o labwc segue com
//! os padrões dele (quem atualiza não vê o mouse mudar sozinho). Os mouses são
//! a categoria `non-touch` do labwc e o touchpad a `touchpad`.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use slint::{ComponentHandle, SharedString, Timer, TimerMode};

use crate::{AppWindow, Mode, Pointer};

/// Quando o touchpad funciona (`sendEventsMode` do labwc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchpadMode {
    On,
    /// Desligado enquanto houver um mouse ligado.
    OffWithMouse,
    Off,
}

/// Como o clique físico do touchpad vira clique direito (`clickMethod`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightClick {
    /// Clicar com dois dedos (`clickfinger`).
    TwoFingers,
    /// Clicar no canto de baixo à direita (`buttonAreas`).
    Corner,
}

/// Escolhas da pessoa. `None` = o padrão do labwc (não vai para o `rc.xml`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Conf {
    /// Velocidade do ponteiro do mouse, de -1 a 1.
    pub mouse_speed: Option<f32>,
    /// Aceleração do mouse (`adaptive`); `false` = `flat`.
    pub mouse_accel: Option<bool>,
    pub mouse_natural: Option<bool>,
    /// Quanto cada passo da roda rola (1 = normal).
    pub scroll_factor: Option<f32>,
    /// Botão principal à direita (mouse e touchpad).
    pub left_handed: Option<bool>,
    pub touchpad: Option<TouchpadMode>,
    pub touchpad_speed: Option<f32>,
    pub tap: Option<bool>,
    pub touchpad_natural: Option<bool>,
    /// Ignora o touchpad enquanto se digita.
    pub disable_while_typing: Option<bool>,
    pub right_click: Option<RightClick>,
}

fn on_off(v: &str) -> Option<bool> {
    match v {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

fn speed(v: &str) -> Option<f32> {
    v.parse::<f32>().ok().filter(|s| s.is_finite()).map(|s| s.clamp(-1.0, 1.0))
}

fn yes_no(b: bool) -> &'static str {
    if b {
        "yes"
    } else {
        "no"
    }
}

impl Conf {
    /// Lê o `mouse.conf`; linha desconhecida ou valor inválido é ignorado.
    pub fn parse(text: &str) -> Conf {
        let mut c = Conf::default();
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=') {
                c.set(key.trim(), value.trim());
            }
        }
        c
    }

    /// Troca uma escolha (`chave`, `valor` como no arquivo). Devolve se a
    /// chave e o valor eram válidos.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        match key {
            "mouse-velocidade" => speed(value).map(|v| self.mouse_speed = Some(v)),
            "mouse-aceleracao" => on_off(value).map(|v| self.mouse_accel = Some(v)),
            "mouse-rolagem-natural" => on_off(value).map(|v| self.mouse_natural = Some(v)),
            "rolagem-velocidade" => value
                .parse::<f32>()
                .ok()
                .filter(|f| f.is_finite())
                .map(|f| self.scroll_factor = Some(f.clamp(0.25, 3.0))),
            "canhoto" => on_off(value).map(|v| self.left_handed = Some(v)),
            "touchpad" => match value {
                "on" => Some(TouchpadMode::On),
                "sem-mouse" => Some(TouchpadMode::OffWithMouse),
                "off" => Some(TouchpadMode::Off),
                _ => None,
            }
            .map(|m| self.touchpad = Some(m)),
            "touchpad-velocidade" => speed(value).map(|v| self.touchpad_speed = Some(v)),
            "touchpad-toque" => on_off(value).map(|v| self.tap = Some(v)),
            "touchpad-rolagem-natural" => on_off(value).map(|v| self.touchpad_natural = Some(v)),
            "touchpad-digitando" => on_off(value).map(|v| self.disable_while_typing = Some(v)),
            "touchpad-clique-direito" => match value {
                "dois-dedos" => Some(RightClick::TwoFingers),
                "canto" => Some(RightClick::Corner),
                _ => None,
            }
            .map(|r| self.right_click = Some(r)),
            _ => None,
        }
        .is_some()
    }

    /// Texto do `mouse.conf` (só o que foi escolhido).
    pub fn to_text(&self) -> String {
        let b = |v: bool| if v { "on" } else { "off" };
        let mut lines = Vec::new();
        if let Some(v) = self.mouse_speed {
            lines.push(format!("mouse-velocidade={v:.2}"));
        }
        if let Some(v) = self.mouse_accel {
            lines.push(format!("mouse-aceleracao={}", b(v)));
        }
        if let Some(v) = self.mouse_natural {
            lines.push(format!("mouse-rolagem-natural={}", b(v)));
        }
        if let Some(v) = self.scroll_factor {
            lines.push(format!("rolagem-velocidade={v:.2}"));
        }
        if let Some(v) = self.left_handed {
            lines.push(format!("canhoto={}", b(v)));
        }
        if let Some(m) = self.touchpad {
            let m = match m {
                TouchpadMode::On => "on",
                TouchpadMode::OffWithMouse => "sem-mouse",
                TouchpadMode::Off => "off",
            };
            lines.push(format!("touchpad={m}"));
        }
        if let Some(v) = self.touchpad_speed {
            lines.push(format!("touchpad-velocidade={v:.2}"));
        }
        if let Some(v) = self.tap {
            lines.push(format!("touchpad-toque={}", b(v)));
        }
        if let Some(v) = self.touchpad_natural {
            lines.push(format!("touchpad-rolagem-natural={}", b(v)));
        }
        if let Some(v) = self.disable_while_typing {
            lines.push(format!("touchpad-digitando={}", b(v)));
        }
        if let Some(r) = self.right_click {
            let r = match r {
                RightClick::TwoFingers => "dois-dedos",
                RightClick::Corner => "canto",
            };
            lines.push(format!("touchpad-clique-direito={r}"));
        }
        lines.iter().map(|l| format!("{l}\n")).collect()
    }

    /// Bloco `<libinput>` do labwc com as escolhas; `None` sem nenhuma.
    pub fn libinput_xml(&self) -> Option<String> {
        let mut mouse = Vec::new();
        if let Some(v) = self.mouse_speed {
            mouse.push(format!("<pointerSpeed>{v:.2}</pointerSpeed>"));
        }
        if let Some(v) = self.mouse_accel {
            mouse.push(format!("<accelProfile>{}</accelProfile>", if v { "adaptive" } else { "flat" }));
        }
        if let Some(v) = self.mouse_natural {
            mouse.push(format!("<naturalScroll>{}</naturalScroll>", yes_no(v)));
        }
        if let Some(v) = self.scroll_factor {
            mouse.push(format!("<scrollFactor>{v:.2}</scrollFactor>"));
        }
        let mut pad = Vec::new();
        if let Some(v) = self.left_handed {
            mouse.push(format!("<leftHanded>{}</leftHanded>", yes_no(v)));
            pad.push(format!("<leftHanded>{}</leftHanded>", yes_no(v)));
        }
        if let Some(m) = self.touchpad {
            let m = match m {
                TouchpadMode::On => "yes",
                TouchpadMode::OffWithMouse => "disabledOnExternalMouse",
                TouchpadMode::Off => "no",
            };
            pad.push(format!("<sendEventsMode>{m}</sendEventsMode>"));
        }
        if let Some(v) = self.touchpad_speed {
            pad.push(format!("<pointerSpeed>{v:.2}</pointerSpeed>"));
        }
        if let Some(v) = self.tap {
            pad.push(format!("<tap>{}</tap>", yes_no(v)));
        }
        if let Some(v) = self.touchpad_natural {
            pad.push(format!("<naturalScroll>{}</naturalScroll>", yes_no(v)));
        }
        if let Some(v) = self.disable_while_typing {
            pad.push(format!("<disableWhileTyping>{}</disableWhileTyping>", yes_no(v)));
        }
        if let Some(r) = self.right_click {
            let r = match r {
                RightClick::TwoFingers => "clickfinger",
                RightClick::Corner => "buttonAreas",
            };
            pad.push(format!("<clickMethod>{r}</clickMethod>"));
        }
        if mouse.is_empty() && pad.is_empty() {
            return None;
        }
        let device = |category: &str, items: &[String]| {
            let mut s = format!("    <device category=\"{category}\">\n");
            for item in items {
                s += &format!("      {item}\n");
            }
            s + "    </device>\n"
        };
        let mut xml = String::from("  <!-- Mouse e touchpad (Configurações → Mouse e touchpad). -->\n  <libinput>\n");
        // O touchpad antes: a categoria mais específica.
        if !pad.is_empty() {
            xml += &device("touchpad", &pad);
        }
        if !mouse.is_empty() {
            xml += &device("non-touch", &mouse);
        }
        Some(xml + "  </libinput>\n")
    }
}

/// Põe o bloco `<libinput>` das escolhas no `rc.xml` (no lugar de um que já
/// houver, ou antes de `</labwc_config>`). Sem escolhas, o texto volta igual.
pub fn apply(xml: &str, conf: &Conf) -> String {
    let Some(block) = conf.libinput_xml() else {
        return xml.to_string();
    };
    if let (Some(a), Some(b)) = (xml.find("<libinput>"), xml.find("</libinput>")) {
        if a < b {
            // Da linha do <libinput> (ou do nosso comentário logo acima dela)
            // até o fim da linha do </libinput>.
            let mut start = xml[..a].rfind('\n').map_or(0, |n| n + 1);
            let above = xml[..start.saturating_sub(1)].rfind('\n').map_or(0, |n| n + 1);
            if xml[above..start].trim_start().starts_with("<!-- Mouse e touchpad") {
                start = above;
            }
            let end = xml[b..].find('\n').map_or(xml.len(), |n| b + n + 1);
            return format!("{}{block}{}", &xml[..start], &xml[end..]);
        }
    }
    match xml.rfind("</labwc_config>") {
        Some(at) => format!("{}{block}{}", &xml[..at], &xml[at..]),
        None => xml.to_string(),
    }
}

/// Algum touchpad em `/proc/bus/input/devices` (o texto): aparelho que é
/// ponteiro (`INPUT_PROP_POINTER`) e conta dedos (`BTN_TOOL_FINGER`). Tela de
/// toque não é ponteiro (é `INPUT_PROP_DIRECT`).
pub fn has_touchpad_in(devices: &str) -> bool {
    /// Bit `n` de um bitmap do kernel (palavras hexadecimais de 64 bits, a
    /// mais alta primeiro).
    fn bit(map: &str, n: usize) -> bool {
        let words: Vec<&str> = map.split_whitespace().collect();
        let Some(word) = words.len().checked_sub(1 + n / 64).and_then(|i| words.get(i)) else {
            return false;
        };
        u64::from_str_radix(word, 16).is_ok_and(|w| w >> (n % 64) & 1 == 1)
    }
    const INPUT_PROP_POINTER: usize = 0;
    const BTN_TOOL_FINGER: usize = 0x145;
    devices.split("\n\n").any(|dev| {
        let field = |name: &str| {
            dev.lines()
                .find_map(|l| l.strip_prefix(&format!("B: {name}=")))
                .unwrap_or("")
        };
        bit(field("PROP"), INPUT_PROP_POINTER) && bit(field("KEY"), BTN_TOOL_FINGER)
    })
}

/// O computador tem touchpad (notebook).
pub fn has_touchpad() -> bool {
    fs::read_to_string("/proc/bus/input/devices").is_ok_and(|t| has_touchpad_in(&t))
}

fn conf_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("kalango/mouse.conf"))
}

/// Escolhas gravadas (vazio sem arquivo).
pub fn load() -> Conf {
    conf_path().and_then(|p| fs::read_to_string(p).ok()).map(|t| Conf::parse(&t)).unwrap_or_default()
}

fn save(conf: &Conf) {
    let Some(path) = conf_path() else { return };
    let result = path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|_| fs::write(&path, conf.to_text()));
    if let Err(err) = result {
        eprintln!("kalango-shell: falha ao gravar {}: {err}", path.display());
    }
}

/// Velocidade (-1 a 1) → posição do controle deslizante (0 a 1).
fn slider(speed: f32) -> f32 {
    (speed + 1.0) / 2.0
}

/// Mostra as escolhas na página (o padrão do labwc onde não há escolha).
fn show(p: &Pointer, c: &Conf) {
    p.set_mouse_speed(slider(c.mouse_speed.unwrap_or(0.0)));
    p.set_mouse_accel(c.mouse_accel.unwrap_or(true));
    p.set_mouse_natural(c.mouse_natural.unwrap_or(false));
    p.set_scroll_factor(c.scroll_factor.unwrap_or(1.0));
    p.set_left_handed(c.left_handed.unwrap_or(false));
    p.set_touchpad_mode(match c.touchpad.unwrap_or(TouchpadMode::On) {
        TouchpadMode::On => 0,
        TouchpadMode::OffWithMouse => 1,
        TouchpadMode::Off => 2,
    });
    p.set_touchpad_speed(slider(c.touchpad_speed.unwrap_or(0.0)));
    p.set_tap(c.tap.unwrap_or(true));
    p.set_touchpad_natural(c.touchpad_natural.unwrap_or(false));
    p.set_disable_while_typing(c.disable_while_typing.unwrap_or(true));
    p.set_right_click(match c.right_click {
        Some(RightClick::TwoFingers) => 0,
        Some(RightClick::Corner) => 1,
        None => -1,
    });
}

/// Área de trabalho: aplica o `mouse.conf` no labwc ao entrar e quando ele
/// muda. Configurações: mostra e grava as escolhas. Os timers precisam ficar
/// vivos.
pub fn install(ui: &AppWindow, mode: Mode) -> Option<Timer> {
    if !crate::shell::session::is_native() {
        return None;
    }
    match mode {
        Mode::Desktop => {
            let mut seen: Option<SystemTime> = None;
            let mut first = true;
            let timer = Timer::default();
            timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
                let now = conf_path().and_then(|p| fs::metadata(p).ok()).and_then(|m| m.modified().ok());
                if first || now != seen {
                    first = false;
                    seen = now;
                    crate::shell::labwc::set_pointer(load());
                }
            });
            Some(timer)
        }
        Mode::Settings => {
            let p = ui.global::<Pointer>();
            p.set_has_touchpad(has_touchpad());
            show(&p, &load());
            let weak = ui.as_weak();
            p.on_set(move |key: SharedString, value: SharedString| {
                let mut conf = load();
                if conf.set(&key, &value) {
                    save(&conf);
                }
                if let Some(ui) = weak.upgrade() {
                    show(&ui.global::<Pointer>(), &conf);
                }
            });
            let weak = ui.as_weak();
            p.on_reset(move || {
                let conf = Conf::default();
                save(&conf);
                if let Some(ui) = weak.upgrade() {
                    show(&ui.global::<Pointer>(), &conf);
                }
            });
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_e_grava_o_arquivo() {
        let c = Conf::parse(
            "mouse-velocidade=0.5\ncanhoto=on\ntouchpad=sem-mouse\ntouchpad-clique-direito=canto\n\
             rolagem-velocidade=9\nmouse-aceleracao=talvez\nlixo\n",
        );
        assert_eq!(c.mouse_speed, Some(0.5));
        assert_eq!(c.left_handed, Some(true));
        assert_eq!(c.touchpad, Some(TouchpadMode::OffWithMouse));
        assert_eq!(c.right_click, Some(RightClick::Corner));
        assert_eq!(c.scroll_factor, Some(3.0));
        assert_eq!(c.mouse_accel, None);
        assert_eq!(Conf::parse(&c.to_text()), c);
        assert_eq!(Conf::parse("mouse-velocidade=-7"), Conf { mouse_speed: Some(-1.0), ..Default::default() });
    }

    #[test]
    fn sem_escolhas_nao_mexe_no_rc_xml() {
        let xml = "<labwc_config>\n  <mouse/>\n</labwc_config>\n";
        assert_eq!(apply(xml, &Conf::default()), xml);
    }

    #[test]
    fn monta_o_libinput_do_labwc() {
        let c = Conf {
            mouse_speed: Some(-0.25),
            mouse_accel: Some(false),
            left_handed: Some(true),
            touchpad: Some(TouchpadMode::OffWithMouse),
            tap: Some(true),
            right_click: Some(RightClick::TwoFingers),
            ..Default::default()
        };
        let xml = apply("<labwc_config>\n  <mouse/>\n</labwc_config>\n", &c);
        let pad = xml.find("<device category=\"touchpad\">").unwrap();
        let mouse = xml.find("<device category=\"non-touch\">").unwrap();
        assert!(pad < mouse);
        assert!(xml.contains("<pointerSpeed>-0.25</pointerSpeed>"));
        assert!(xml.contains("<accelProfile>flat</accelProfile>"));
        assert!(xml.contains("<sendEventsMode>disabledOnExternalMouse</sendEventsMode>"));
        assert!(xml.contains("<clickMethod>clickfinger</clickMethod>"));
        assert_eq!(xml.matches("<leftHanded>yes</leftHanded>").count(), 2);
        assert!(xml.trim_end().ends_with("</libinput>\n</labwc_config>"));
        // Aplicado de novo: troca o bloco, não acrescenta outro.
        let again = apply(&xml, &Conf { tap: Some(false), ..Default::default() });
        assert_eq!(again.matches("<libinput>").count(), 1);
        assert!(again.contains("<tap>no</tap>") && !again.contains("clickfinger"));
        assert!(again.contains("<mouse/>"));
    }

    #[test]
    fn acha_o_touchpad() {
        let notebook = "I: Bus=0011 Vendor=0002 Product=0007 Version=01b1\n\
                        N: Name=\"SynPS/2 Synaptics TouchPad\"\n\
                        B: PROP=5\n\
                        B: EV=b\n\
                        B: KEY=e520 10000 0 0 0 0\n\
                        B: ABS=660800011000003\n\n\
                        I: Bus=0003\nN: Name=\"Logitech Wireless Mouse\"\nB: PROP=0\nB: KEY=ffff0000 0 0 0 0\n";
        assert!(has_touchpad_in(notebook));
        // Mouse comum e tela de toque (PROP=2, direta) não são touchpad.
        let desktop = "N: Name=\"Logitech Wireless Mouse\"\nB: PROP=0\nB: KEY=1f0000 0 0 0 0\n\n\
                       N: Name=\"ELAN Touchscreen\"\nB: PROP=2\nB: KEY=400 0 0 0 0 0\n";
        assert!(!has_touchpad_in(desktop));
    }
}
