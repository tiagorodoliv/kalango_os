//! Ajustes do compositor (labwc) feitos pelo shell na sessão real.
//!
//! O labwc reserva a faixa da dock com `<margin bottom/left/right="...">` no
//! `rc.xml`, para apps maximizados não ficarem por cima dela. Quando a dock
//! muda de tamanho, de borda, de estilo ou passa a se esconder
//! (Configurações → Barra de tarefas), o shell gera `~/.config/labwc/rc.xml`:
//! uma cópia do arquivo do sistema (`/etc/xdg/labwc/rc.xml`) só com as
//! margens trocadas, e pede ao labwc para
//! reler a configuração (`labwc --reconfigure`).
//!
//! A cópia leva uma marca na primeira linha. Um `rc.xml` do usuário sem a
//! marca (feito à mão) nunca é sobrescrito. Com a margem igual à do sistema,
//! a cópia é apagada e o labwc volta a usar o arquivo do sistema.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Marca da cópia gerada pelo shell (primeira linha depois do `<?xml ?>`).
pub const MARK: &str = "<!-- Gerado pelo kalango-shell (Configurações → Barra de tarefas). -->";

/// Margens que o labwc reserva nas bordas (a de cima é sempre a da barra).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Margins {
    pub bottom: u32,
    pub left: u32,
    pub right: u32,
}

impl Margins {
    fn get(&self, attr: &str) -> u32 {
        match attr {
            "bottom" => self.bottom,
            "left" => self.left,
            _ => self.right,
        }
    }
}

/// Posição (início, fim) da tag `<margin ...>` no texto.
fn margin_tag(xml: &str) -> Option<(usize, usize)> {
    let start = xml.find("<margin")?;
    Some((start, start + xml[start..].find('>')?))
}

/// Troca (ou acrescenta) um atributo numérico da tag `<margin>`.
fn set_attr(xml: &str, attr: &str, value: u32) -> Option<String> {
    let (start, end) = margin_tag(xml)?;
    let key = format!(" {attr}=\"");
    match xml[start..end].find(&key) {
        Some(pos) => {
            let from = start + pos + key.len();
            let to = from + xml[from..].find('"')?;
            Some(format!("{}{value}{}", &xml[..from], &xml[to..]))
        }
        None => {
            let at = start + "<margin".len();
            Some(format!("{}{key}{value}\"{}", &xml[..at], &xml[at..]))
        }
    }
}

/// Troca as margens de baixo, da esquerda e da direita da tag `<margin>`
/// do `rc.xml`. `None` se o arquivo não tem a tag.
pub fn replace_margins(xml: &str, m: Margins) -> Option<String> {
    ["bottom", "left", "right"]
        .iter()
        .try_fold(xml.to_string(), |text, attr| set_attr(&text, attr, m.get(attr)))
}

/// Lê as margens da tag `<margin>` (atributo ausente = 0).
pub fn margins_of(xml: &str) -> Option<Margins> {
    let (start, end) = margin_tag(xml)?;
    let tag = &xml[start..end];
    let read = |attr: &str| {
        let key = format!(" {attr}=\"");
        tag.find(&key)
            .and_then(|p| tag[p + key.len()..].split('"').next())
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    };
    Some(Margins { bottom: read("bottom"), left: read("left"), right: read("right") })
}

/// Margem de cima da tag `<margin>` (a barra), 35 px sem a tag.
pub fn top_margin_of(xml: &str) -> u32 {
    margin_tag(xml)
        .and_then(|(start, end)| {
            let tag = &xml[start..end];
            let p = tag.find(" top=\"")?;
            tag[p + 6..].split('"').next()?.trim().parse().ok()
        })
        .unwrap_or(35)
}

/// Margens que o labwc usa agora: a de cima e as da dock, do `rc.xml` do
/// usuário (o gerado pelo shell) ou, sem ele, do sistema.
pub fn current_margins() -> (u32, Margins) {
    let xml = user_rc()
        .and_then(|p| fs::read_to_string(p).ok())
        .or_else(|| system_rc().and_then(|p| fs::read_to_string(p).ok()))
        .unwrap_or_default();
    (top_margin_of(&xml), margins_of(&xml).unwrap_or_default())
}

/// Põe a marca da cópia gerada logo depois da declaração `<?xml ?>`.
pub fn with_mark(xml: &str) -> String {
    match xml.find("?>") {
        Some(end) if xml.trim_start().starts_with("<?xml") => {
            format!("{}\n{MARK}{}", &xml[..end + 2], &xml[end + 2..])
        }
        _ => format!("{MARK}\n{xml}"),
    }
}

/// `rc.xml` do sistema: o primeiro de `$XDG_CONFIG_DIRS` (padrão `/etc/xdg`).
fn system_rc() -> Option<PathBuf> {
    let dirs = std::env::var("XDG_CONFIG_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/etc/xdg".into());
    dirs.split(':')
        .map(|d| PathBuf::from(d).join("labwc/rc.xml"))
        .find(|p| p.is_file())
}

/// `rc.xml` do usuário (`$XDG_CONFIG_HOME/labwc/rc.xml`).
fn user_rc() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("labwc/rc.xml"))
}

/// Troca os atributos de uma ação na regra de janela `identifier`
/// (`<action name="MoveTo" x="0" y="0" />` → `attrs`). `None` se não houver.
pub fn replace_action(xml: &str, identifier: &str, action: &str, attrs: &str) -> Option<String> {
    let rule = xml.find(&format!("<windowRule identifier=\"{identifier}\""))?;
    let end = rule + xml[rule..].find("</windowRule>")?;
    let tag = format!("<action name=\"{action}\"");
    let at = rule + xml[rule..end].find(&tag)?;
    let close = at + xml[at..].find("/>")? + 2;
    Some(format!("{}{tag} {attrs} />{}", &xml[..at], &xml[close..]))
}

/// Troca a posição e o tamanho (`MoveTo` e `ResizeTo`) da regra da janela
/// da dock (`kalango-dock`). `None` se o `rc.xml` não tem a regra.
pub fn replace_dock_geometry(xml: &str, g: DockGeometry) -> Option<String> {
    replace_geometry(xml, "kalango-dock", g)
}

/// Troca `ResizeTo` e `MoveTo` da regra da janela `identifier`.
fn replace_geometry(xml: &str, identifier: &str, g: DockGeometry) -> Option<String> {
    let xml = replace_action(xml, identifier, "ResizeTo", &format!("width=\"{}\" height=\"{}\"", g.width, g.height))?;
    replace_action(&xml, identifier, "MoveTo", &format!("x=\"{}\" y=\"{}\"", g.x, g.y))
}

/// Põe as margens só no monitor principal (`<margin output="eDP-1" ...>`):
/// os outros monitores não têm barra nem dock.
pub fn set_margin_output(xml: &str, output: &str) -> Option<String> {
    let (start, end) = margin_tag(xml)?;
    let tag = &xml[start..end];
    let new_tag = match tag.find(" output=\"") {
        Some(p) => {
            let from = p + " output=\"".len();
            let to = from + tag[from..].find('"')?;
            format!("{}{output}{}", &tag[..from], &tag[to..])
        }
        None => format!("<margin output=\"{output}\"{}", &tag["<margin".len()..]),
    };
    Some(format!("{}{new_tag}{}", &xml[..start], &xml[end..]))
}

/// Regras das janelas de fundo dos monitores extras (`kalango-fundo-<saída>`):
/// papel de parede em tela cheia naquele monitor, atrás de tudo.
pub fn background_rules(outputs: &[(String, i32, i32)]) -> String {
    let mut text = String::new();
    for (name, x, y) in outputs {
        text += &format!(
            "    <windowRule identifier=\"kalango-fundo-{name}\" serverDecoration=\"no\" skipTaskbar=\"yes\" skipWindowSwitcher=\"yes\">\n"
        );
        // MoveToOutput (e não MoveTo): o ToggleFullscreen seguinte usa o
        // monitor em foco, e só assim a janela vai para o monitor certo.
        let _ = (x, y);
        text += &format!("      <action name=\"MoveToOutput\" output=\"{name}\" />\n");
        text += "      <action name=\"ToggleFullscreen\"/>\n";
        text += "      <action name=\"ToggleAlwaysOnBottom\"/>\n";
        text += "      <action name=\"ToggleOmnipresent\"/>\n";
        text += "    </windowRule>\n";
    }
    text
}

/// Posição e tamanho da janela da dock, em px lógicos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// O que o shell quer no `rc.xml` do usuário.
#[derive(Default, Clone)]
struct Wanted {
    margins: Option<Margins>,
    dock: Option<DockGeometry>,
    /// Faixa da dock escondida (`kalango-dock-gatilho`, `src/shell/dock.rs`).
    dock_trigger: Option<DockGeometry>,
    /// Monitor principal (nome e origem): margens e área de trabalho nele.
    primary: Option<(String, i32, i32)>,
    /// Monitores extras (nome e origem) com janela de fundo.
    backgrounds: Vec<(String, i32, i32)>,
    /// Botões das janelas (`src/settings/window_buttons.rs`): nome do tema
    /// do labwc e ordem dos botões. `None` = os do labwc.
    window_theme: Option<(String, String)>,
    /// Atalhos de teclado da pessoa (`src/settings/shortcuts.rs`).
    shortcuts: Option<crate::settings::shortcuts::Conf>,
    /// Num Lock ao iniciar o labwc (`src/shell/numlock.rs`): o último estado.
    numlock: Option<bool>,
    /// Mouse e touchpad (`src/settings/pointer.rs`).
    pointer: Option<crate::settings::pointer::Conf>,
}

static WANTED: std::sync::Mutex<Option<Wanted>> = std::sync::Mutex::new(None);

fn update(f: impl FnOnce(&mut Wanted)) -> bool {
    if let Ok(mut w) = WANTED.lock() {
        f(w.get_or_insert_with(Wanted::default));
    }
    sync()
}

/// Ajusta as margens da dock no labwc e pede para ele reler a configuração.
/// Não faz nada fora do labwc (`$LABWC_PID` ausente) ou se o usuário tem um
/// `rc.xml` próprio.
pub fn set_dock_margins(margins: Margins) {
    update(|w| w.margins = Some(margins));
}

/// Atalhos de teclado trocados e próprios (Configurações → Idioma e região).
pub fn set_shortcuts(conf: crate::settings::shortcuts::Conf) -> bool {
    update(|w| w.shortcuts = (conf != Default::default()).then_some(conf))
}

/// Mouse e touchpad da pessoa (Configurações → Mouse e touchpad); o
/// `labwc --reconfigure` aplica nos aparelhos já ligados.
pub fn set_pointer(conf: crate::settings::pointer::Conf) -> bool {
    update(|w| w.pointer = (conf != Default::default()).then_some(conf))
}

/// Num Lock ligado/desligado quando o labwc inicia (ver [`set_numlock_xml`]).
pub fn set_numlock(on: Option<bool>) -> bool {
    update(|w| w.numlock = on)
}

/// Põe `<numlock>on|off</numlock>` no começo do primeiro `<keyboard>` (tira
/// um que já houver). `None` se não há `<keyboard>`.
pub fn set_numlock_xml(xml: &str, on: bool) -> Option<String> {
    let mut xml = xml.to_string();
    while let (Some(a), Some(b)) = (xml.find("<numlock>"), xml.find("</numlock>")) {
        if b < a {
            break;
        }
        // Tira também o recuo e a quebra de linha da linha antiga.
        let start = xml[..a].rfind('\n').map_or(a, |n| if xml[n + 1..a].trim().is_empty() { n } else { a });
        xml.replace_range(start..b + "</numlock>".len(), "");
    }
    let at = xml.find("<keyboard>")? + "<keyboard>".len();
    let value = if on { "on" } else { "off" };
    xml.insert_str(at, &format!("\n    <numlock>{value}</numlock>"));
    Some(xml)
}

/// Posição e tamanho da janela da dock (`src/shell/dock.rs`); `None` = a do
/// sistema. Devolve se o `rc.xml` ficou como pedido (a dock pode ser aberta).
pub fn set_dock_geometry(position: Option<DockGeometry>) -> bool {
    update(|w| w.dock = position)
}

/// Posição e tamanho da faixa da dock escondida (`None` = sem faixa). Devolve
/// se o `rc.xml` ficou como pedido (a faixa pode ser aberta).
pub fn set_dock_trigger(position: Option<DockGeometry>) -> bool {
    update(|w| w.dock_trigger = position)
}

/// Regra da faixa da dock escondida. Fica aqui (e não só no rc.xml do
/// sistema) porque quem atualiza só pelo apt tem o rc.xml de uma ISO antiga.
const TRIGGER_RULE: &str = r#"    <!-- Faixa da dock escondida (modo dock-gatilho do kalango-shell): 2 px na borda,
         sempre por cima; o mouse encosta e a dock aparece. Posição trocada pelo shell. -->
    <windowRule identifier="kalango-dock-gatilho"
                serverDecoration="no"
                skipTaskbar="yes"
                skipWindowSwitcher="yes"
                fixedPosition="yes">
      <action name="ToggleAlwaysOnTop"/>
      <action name="ToggleOmnipresent"/>
      <action name="ResizeTo" width="1" height="1" />
      <action name="MoveTo" x="0" y="0" />
    </windowRule>
"#;

/// Atalhos da captura de tela (`src/shell/capture.rs`), para os sistemas cujo
/// rc.xml veio de uma ISO anterior a ela (só atualizam pelo apt).
const CAPTURE_KEYS: &str = r#"    <!-- Captura de tela: Print, Shift+Print e Ctrl+Shift+Alt+R. -->
    <keybind key="Print">
      <action name="Execute" command="kalango-shell --captura" />
    </keybind>
    <keybind key="S-Print">
      <action name="Execute" command="kalango-shell --captura=tela" />
    </keybind>
    <keybind key="C-S-A-r">
      <action name="Execute" command="kalango-shell --captura=video" />
    </keybind>
"#;

/// Teclas de mídia (`kalango-midia`), para os sistemas cujo rc.xml veio de
/// uma ISO anterior a elas: o mesmo bloco do rc.xml do sistema.
const MEDIA_KEYS: &str = r#"    <!-- Teclas de mídia (kalango-midia): volume, brilho e player, com o valor no
         centro da barra; calculadora, arquivos, navegador e busca. -->
    <keybind key="XF86AudioRaiseVolume" allowWhenLocked="yes"><action name="Execute" command="kalango-midia volume-mais" /></keybind>
    <keybind key="XF86AudioLowerVolume" allowWhenLocked="yes"><action name="Execute" command="kalango-midia volume-menos" /></keybind>
    <keybind key="XF86AudioMute" allowWhenLocked="yes"><action name="Execute" command="kalango-midia mudo" /></keybind>
    <keybind key="XF86AudioMicMute" allowWhenLocked="yes"><action name="Execute" command="kalango-midia microfone" /></keybind>
    <keybind key="XF86MonBrightnessUp" allowWhenLocked="yes"><action name="Execute" command="kalango-midia brilho-mais" /></keybind>
    <keybind key="XF86MonBrightnessDown" allowWhenLocked="yes"><action name="Execute" command="kalango-midia brilho-menos" /></keybind>
    <keybind key="XF86AudioPlay" allowWhenLocked="yes"><action name="Execute" command="kalango-midia tocar" /></keybind>
    <keybind key="XF86AudioPause" allowWhenLocked="yes"><action name="Execute" command="kalango-midia tocar" /></keybind>
    <keybind key="XF86AudioNext" allowWhenLocked="yes"><action name="Execute" command="kalango-midia proxima" /></keybind>
    <keybind key="XF86AudioPrev" allowWhenLocked="yes"><action name="Execute" command="kalango-midia anterior" /></keybind>
    <keybind key="XF86AudioStop" allowWhenLocked="yes"><action name="Execute" command="kalango-midia parar" /></keybind>
    <keybind key="XF86Calculator"><action name="Execute" command="kalango-shell --calculadora" /></keybind>
    <keybind key="XF86Explorer"><action name="Execute" command="thunar" /></keybind>
    <keybind key="XF86MyComputer"><action name="Execute" command="thunar" /></keybind>
    <keybind key="XF86HomePage"><action name="Execute" command="x-www-browser" /></keybind>
    <keybind key="XF86WWW"><action name="Execute" command="x-www-browser" /></keybind>
    <keybind key="XF86Search"><action name="Execute" command="kalango-shell --launcher" /></keybind>
    <keybind key="XF86Mail"><action name="Execute" command="xdg-email" /></keybind>
    <keybind key="XF86Tools"><action name="Execute" command="kalango-shell --settings" /></keybind>
"#;

/// Tecla de e-mail: abre o programa de e-mail padrão.
const MAIL_KEY: &str = "    <keybind key=\"XF86Mail\"><action name=\"Execute\" command=\"xdg-email\" /></keybind>\n";

/// Super+Esc encerra a tela vista por outro aparelho (src/shell/devices.rs).
const STOP_SCREEN_KEY: &str = "    <keybind key=\"W-Escape\"><action name=\"Execute\" command=\"kalango-shell --parar-tela\" /></keybind>\n";

/// Regra da ferramenta de captura (como a do calendário).
const CAPTURE_RULE: &str = r#"    <windowRule identifier="kalango-captura"
                serverDecoration="no"
                skipTaskbar="yes"
                skipWindowSwitcher="yes">
      <action name="MoveToOutput" output="" />
      <action name="ToggleFullscreen"/>
      <action name="ToggleAlwaysOnTop"/>
      <action name="ToggleOmnipresent"/>
    </windowRule>
"#;

/// Atalhos do assistente de encaixe (entraram depois: ISO antiga não tem).
/// Mesmo texto do `rc.xml` do sistema.
const SNAP_KEYS: &str = r#"    <keybind key="W-Left">
      <action name="SnapToEdge" direction="left" />
      <action name="Execute" command="kalango-shell --encaixe left" />
    </keybind>
    <keybind key="W-Right">
      <action name="SnapToEdge" direction="right" />
      <action name="Execute" command="kalango-shell --encaixe right" />
    </keybind>
    <keybind key="XF86Launch5"><action name="SnapToEdge" direction="left" /></keybind>
    <keybind key="XF86Launch6"><action name="SnapToEdge" direction="right" /></keybind>
    <keybind key="XF86Launch7"><action name="SnapToEdge" direction="up" /></keybind>
    <keybind key="XF86Launch8"><action name="SnapToEdge" direction="down" /></keybind>
"#;

/// Põe os atalhos do assistente de encaixe antes do `</keyboard>`, se ainda
/// não houver.
fn ensure_snap_keys(xml: &str) -> String {
    if xml.contains("kalango-shell --encaixe") {
        return xml.to_string();
    }
    match xml.rfind("</keyboard>") {
        Some(at) => format!("{}{SNAP_KEYS}  {}", xml[..at].trim_end_matches(' '), &xml[at..]),
        None => xml.to_string(),
    }
}

/// Resistência das bordas desligada (entrou depois: ISO antiga não tem).
const RESISTANCE: &str = "  <resistance>
    <screenEdgeStrength>0</screenEdgeStrength>
    <windowEdgeStrength>0</windowEdgeStrength>
    <unSnapThreshold>10</unSnapThreshold>
  </resistance>
";

/// Põe a `<resistance>` sem ímã nas bordas depois do `<snapping>`, se ainda não
/// houver: com a padrão a janela parava na borda da área útil e o mouse seguia
/// sem ela ao arrastar para encaixar.
fn ensure_resistance(xml: &str) -> String {
    if xml.contains("<resistance>") {
        return xml.to_string();
    }
    let Some(end) = xml.find("</snapping>").map(|i| i + "</snapping>".len()) else {
        return xml.to_string();
    };
    let line_end = xml[end..].find('\n').map_or(xml.len(), |i| end + i + 1);
    format!("{}{RESISTANCE}{}", &xml[..line_end], &xml[line_end..])
}

/// Põe os atalhos e a regra da captura de tela e as teclas de mídia no
/// rc.xml, se ainda não houver
/// (sem `<keyboard>`/`<windowRules>` onde pôr, deixa como está).
fn ensure_capture(xml: &str) -> String {
    let mut xml = xml.to_string();
    if !xml.contains("kalango-shell --captura\"") {
        if let Some(at) = xml.rfind("</keyboard>") {
            xml = format!("{}{CAPTURE_KEYS}  {}", xml[..at].trim_end_matches(' '), &xml[at..]);
        }
    }
    if !xml.contains("kalango-midia volume-mais") {
        if let Some(at) = xml.rfind("</keyboard>") {
            xml = format!("{}{MEDIA_KEYS}  {}", xml[..at].trim_end_matches(' '), &xml[at..]);
        }
    }
    // Tecla de e-mail (entrou depois do bloco das teclas de mídia).
    if !xml.contains("XF86Mail") {
        if let Some(at) = xml.rfind("</keyboard>") {
            xml = format!(
                "{}{MAIL_KEY}  {}",
                xml[..at].trim_end_matches(' '),
                &xml[at..]
            );
        }
    }
    // Super+Esc: parar de mostrar a tela a outro aparelho.
    if !xml.contains("--parar-tela") {
        if let Some(at) = xml.rfind("</keyboard>") {
            xml = format!("{}{STOP_SCREEN_KEY}  {}", xml[..at].trim_end_matches(' '), &xml[at..]);
        }
    }
    if !xml.contains("<windowRule identifier=\"kalango-captura\"") {
        if let Some(at) = xml.rfind("</windowRules>") {
            xml = format!("{}{CAPTURE_RULE}  {}", xml[..at].trim_end_matches(' '), &xml[at..]);
        }
    }
    xml
}

/// Põe a regra da faixa da dock escondida no rc.xml, se ainda não houver.
fn ensure_trigger_rule(xml: &str) -> Option<String> {
    if xml.contains("<windowRule identifier=\"kalango-dock-gatilho\"") {
        return Some(xml.to_string());
    }
    let at = xml.rfind("</windowRules>")?;
    Some(format!("{}{TRIGGER_RULE}  {}", xml[..at].trim_end_matches(' '), &xml[at..]))
}

/// Tema dos botões das janelas e a ordem deles na barra de título (`None` =
/// os padrões do labwc).
pub fn set_window_theme(theme: Option<(String, String)>) -> bool {
    update(|w| w.window_theme = theme)
}

/// `<theme>` com o nome do tema e a ordem dos botões (`<titlebar><layout>`).
pub fn set_theme(xml: &str, name: &str, layout: &str) -> Option<String> {
    let at = xml.find("<theme>")? + "<theme>".len();
    // Sem nome: botões do próprio labwc, só em outra ordem.
    let name = if name.is_empty() { String::new() } else { format!("\n    <name>{name}</name>") };
    let insert = format!(
        "\n    <!-- Botões das janelas (Configurações → Aparência). -->{name}\n    \
         <titlebar><layout>{layout}</layout></titlebar>"
    );
    Some(format!("{}{}{}", &xml[..at], insert, &xml[at..]))
}

/// Monitores (`src/shell/outputs.rs`): o principal e os extras com fundo. Devolve
/// se o `rc.xml` ficou como pedido.
pub fn set_outputs(primary: Option<(String, i32, i32)>, backgrounds: Vec<(String, i32, i32)>) -> bool {
    update(|w| {
        w.primary = primary;
        w.backgrounds = backgrounds;
    })
}

/// Monta o `rc.xml` do usuário a partir do do sistema (`None` = algo faltou).
fn build(system_xml: &str, w: &Wanted) -> Option<String> {
    let mut xml = ensure_snap_keys(&ensure_resistance(&ensure_capture(system_xml)));
    // Terminal com abas (Ptyxis pelo kalango-terminal) no Super+Enter, também
    // para quem tem o rc.xml de uma ISO anterior (ainda com o foot).
    xml = xml.replacen(
        "<keybind key=\"W-Return\">\n      <action name=\"Execute\" command=\"foot\" />",
        "<keybind key=\"W-Return\">\n      <action name=\"Execute\" command=\"kalango-terminal\" />",
        1,
    );
    if let Some(conf) = &w.shortcuts {
        xml = crate::settings::shortcuts::apply(&xml, conf);
    }
    if let Some(on) = w.numlock {
        xml = set_numlock_xml(&xml, on)?;
    }
    if let Some(conf) = &w.pointer {
        xml = crate::settings::pointer::apply(&xml, conf);
    }
    if let Some(m) = w.margins {
        if margins_of(&xml) != Some(m) {
            xml = replace_margins(&xml, m)?;
        }
    }
    if let Some((name, x, y)) = &w.primary {
        // Só com mais de um monitor: com um, a margem vale para ele de qualquer jeito.
        if !w.backgrounds.is_empty() {
            xml = set_margin_output(&xml, name)?;
        }
        let _ = (x, y);
        xml = replace_action(&xml, "kalango-shell", "MoveToOutput", &format!("output=\"{name}\""))?;
        // O menu da dock, o menu de apps e o painel rápido também (ficam junto
        // da barra e da dock). Sem isso abriam no monitor em foco.
        for rule in ["kalango-dock-menu", "kalango-launcher", "kalango-quick-settings", "kalango-calendario", "kalango-captura"] {
            if let Some(x) = replace_action(&xml, rule, "MoveToOutput", &format!("output=\"{name}\"")) {
                xml = x;
            }
        }
    }
    if let Some(g) = w.dock {
        xml = replace_dock_geometry(&xml, g)?;
    }
    if let Some(g) = w.dock_trigger {
        xml = replace_geometry(&ensure_trigger_rule(&xml)?, "kalango-dock-gatilho", g)?;
    }
    if let Some((name, layout)) = &w.window_theme {
        xml = set_theme(&xml, name, layout)?;
    }
    if !w.backgrounds.is_empty() {
        let at = xml.rfind("</windowRules>")?;
        xml.insert_str(at, &background_rules(&w.backgrounds));
    }
    Some(xml)
}

/// Já reajustou as janelas maximizadas ao abrir (ver [`sync`]).
static REFIT_ON_START: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Gera (ou apaga) a cópia do `rc.xml` do usuário com o que o shell quer e
/// pede ao labwc para reler. Devolve se a cópia ficou como pedida.
fn sync() -> bool {
    if std::env::var_os("LABWC_PID").is_none() {
        return false;
    }
    let (Some(system), Some(user)) = (system_rc(), user_rc()) else {
        return false;
    };
    let Ok(system_xml) = fs::read_to_string(&system) else {
        return false;
    };
    let current = fs::read_to_string(&user).ok();
    if current.as_deref().is_some_and(|text| !text.contains(MARK)) {
        eprintln!("kalango-shell: {} foi feito à mão; a margem da dock não muda", user.display());
        return false;
    }
    let wanted = WANTED.lock().ok().and_then(|w| w.clone()).unwrap_or_default();
    let Some(xml) = build(&system_xml, &wanted) else {
        eprintln!("kalango-shell: o rc.xml do sistema não tem o que o shell precisa trocar");
        return false;
    };
    // Margem que o labwc usa agora (a do arquivo do usuário ou a do sistema)
    // e a nova: se mudar, as janelas maximizadas precisam se reajustar.
    let margins_before = margins_of(current.as_deref().unwrap_or(&system_xml));
    // Na primeira vez neste processo também: janelas que ficaram com a margem
    // velha (ex.: a área de trabalho reiniciada depois de uma atualização).
    let first = !REFIT_ON_START.swap(true, std::sync::atomic::Ordering::Relaxed);
    let margins_changed = first || margins_before != margins_of(&xml);
    // Igual ao sistema: sem cópia (atualizações do rc.xml do sistema valem).
    let wanted = (xml != system_xml).then(|| with_mark(&xml));
    if wanted == current {
        if first {
            refit_maximized_later();
        }
        return true;
    }
    let result = match &wanted {
        Some(xml) => user
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|_| fs::write(&user, xml)),
        None => fs::remove_file(&user),
    };
    if let Err(err) = result {
        eprintln!("kalango-shell: falha ao gravar {}: {err}", user.display());
        return false;
    }
    let _ = Command::new("labwc")
        .arg("--reconfigure")
        .stdin(Stdio::null())
        .status();
    if margins_changed {
        refit_maximized_later();
    }
    true
}

/// Faz o labwc aplicar a margem nova: ajusta a área útil e as janelas
/// maximizadas (ficam rentes à dock, ou na tela toda com a dock escondida).
///
/// O labwc 0.8 relê o `<margin>` no `--reconfigure`, mas só recalcula a área
/// útil quando a configuração dos monitores muda (`output_config_apply` →
/// `output_update_for_layout_change`, que também rearruma as janelas). Por
/// isso o shell reaplica a configuração de um monitor sem mudar nada
/// (`wlr-randr --output X --on`): o wlroots descarta os campos iguais, então
/// a tela não pisca. Sem isso as janelas maximizadas ficavam com a margem
/// velha (ex.: por baixo da dock depois de "Solta da borda" ou do botão novo).
///
/// O `labwc --reconfigure` só manda o sinal e volta na hora; a espera de
/// meio segundo dá tempo de ele reler a configuração.
fn refit_maximized_later() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let Ok(out) = Command::new("wlr-randr").stdin(Stdio::null()).stderr(Stdio::null()).output() else {
            return;
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let Some(output) = crate::settings::displays::parse(&text).into_iter().find(|o| o.enabled) else {
            return;
        };
        let _ = Command::new("wlr-randr")
            .args(["--output", &output.name, "--on"])
            .stdin(Stdio::null())
            .status();
    });
}

/// Marca do `menu.xml` gerado pelo shell.
pub const MENU_MARK: &str = "<!-- Gerado pelo kalango-shell (menu de layouts das janelas). -->";

/// `menu.xml` com o menu de layouts (`kalango-layouts`): botão direito no
/// maximizar ou Super+Z. As regiões estão no `rc.xml` do sistema.
pub fn layouts_menu() -> String {
    use crate::common::i18n::tr;
    let item = |label: &str, action: &str| format!("    <item label=\"{label}\">{action}</item>\n");
    let region = |r: &str| format!("<action name=\"SnapToRegion\" region=\"{r}\" />");
    let mut xml = format!(
        "<?xml version=\"1.0\"?>\n{MENU_MARK}\n<openbox_menu>\n  <menu id=\"kalango-layouts\" label=\"{}\">\n",
        tr("Layouts", "Layouts")
    );
    xml += &item(tr("Left half", "Metade esquerda"), &region("esquerda"));
    xml += &item(tr("Right half", "Metade direita"), &region("direita"));
    xml += "    <separator />\n";
    xml += &item(tr("Top left", "Canto superior esquerdo"), &region("sup-esquerda"));
    xml += &item(tr("Top right", "Canto superior direito"), &region("sup-direita"));
    xml += &item(tr("Bottom left", "Canto inferior esquerdo"), &region("inf-esquerda"));
    xml += &item(tr("Bottom right", "Canto inferior direito"), &region("inf-direita"));
    xml += "    <separator />\n";
    xml += &item(tr("Maximize", "Maximizar"), "<action name=\"Maximize\" />");
    xml += &item(tr("Restore", "Restaurar"), "<action name=\"UnSnap\" /><action name=\"UnMaximize\" />");
    xml += "  </menu>\n</openbox_menu>\n";
    xml
}

/// Grava `~/.config/labwc/menu.xml` no idioma da sessão (se mudou) e pede ao
/// labwc para reler. Um `menu.xml` feito à mão (sem a marca) fica intocado.
pub fn sync_layouts_menu() {
    if std::env::var_os("LABWC_PID").is_none() {
        return;
    }
    let Some(dir) = user_rc().and_then(|p| p.parent().map(PathBuf::from)) else {
        return;
    };
    let path = dir.join("menu.xml");
    let current = fs::read_to_string(&path).ok();
    if current.as_deref().is_some_and(|t| !t.contains(MENU_MARK)) {
        return;
    }
    let wanted = layouts_menu();
    if current.as_deref() == Some(wanted.as_str()) {
        return;
    }
    if fs::create_dir_all(&dir).and_then(|_| fs::write(&path, wanted)).is_ok() {
        let _ = Command::new("labwc").arg("--reconfigure").stdin(Stdio::null()).status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn num_lock_no_rc_xml() {
        let xml = "<labwc_config>\n  <keyboard>\n    <keybind key=\"W-a\"/>\n  </keyboard>\n</labwc_config>\n";
        let on = set_numlock_xml(xml, true).unwrap();
        assert!(on.contains("<keyboard>\n    <numlock>on</numlock>\n    <keybind"));
        let off = set_numlock_xml(&on, false).unwrap();
        assert_eq!(off.matches("<numlock>").count(), 1);
        assert!(off.contains("<numlock>off</numlock>"));
        assert_eq!(set_numlock_xml(&off, true).unwrap(), on);
        assert!(set_numlock_xml("<labwc_config/>", true).is_none());
    }

    /// Comentários XML bem formados: `--` dentro de `<!-- -->` é proibido e o
    /// labwc perde as regras dali para frente (a dock escondida abria no meio
    /// da tela, atrás das janelas, em 2026-11-17).
    fn comments_ok(xml: &str) -> Result<(), String> {
        let mut rest = xml;
        while let Some(start) = rest.find("<!--") {
            let after = &rest[start + 4..];
            let end = after.find("-->").ok_or("comentário sem fim")?;
            let inner = &after[..end];
            if inner.contains("--") || inner.ends_with('-') {
                return Err(format!("\"--\" dentro do comentário: {inner}"));
            }
            rest = &after[end + 3..];
        }
        Ok(())
    }

    #[test]
    fn atalhos_do_encaixe() {
        let antigo = "<labwc_config>\n  <keyboard>\n    <default />\n  </keyboard>\n</labwc_config>\n";
        let novo = ensure_snap_keys(antigo);
        assert!(novo.contains("    <keybind key=\"W-Left\">\n      <action name=\"SnapToEdge\" direction=\"left\" />"));
        assert!(novo.contains("XF86Launch8\"><action name=\"SnapToEdge\" direction=\"down\" /></keybind>\n  </keyboard>"));
        assert_eq!(ensure_snap_keys(&novo), novo);
        // O do sistema já tem, com o mesmo texto.
        let system = include_str!("../../distro/config/includes.chroot/etc/xdg/labwc/rc.xml");
        assert_eq!(ensure_snap_keys(system), system);
        assert!(system.contains(SNAP_KEYS));
    }

    #[test]
    fn margem_de_cima() {
        assert_eq!(top_margin_of("<margin top=\"40\" bottom=\"70\" />"), 40);
        assert_eq!(top_margin_of("<margin output=\"DP-1\" top=\"35\" />"), 35);
        assert_eq!(top_margin_of("<labwc_config/>"), 35);
    }

    #[test]
    fn resistencia_acrescentada_uma_vez() {
        let antigo = "<labwc_config>\n  <snapping>\n    <range>8</range>\n  </snapping>\n  <mouse />\n</labwc_config>\n";
        let novo = ensure_resistance(antigo);
        assert!(novo.contains("  </snapping>\n  <resistance>\n    <screenEdgeStrength>0</screenEdgeStrength>"));
        assert!(novo.contains("</resistance>\n  <mouse />"));
        assert_eq!(ensure_resistance(&novo), novo);
        let system = include_str!("../../distro/config/includes.chroot/etc/xdg/labwc/rc.xml");
        assert_eq!(ensure_resistance(system), system);
    }

    #[test]
    fn rc_xml_gerado_e_bem_formado() {
        let system = include_str!("../../distro/config/includes.chroot/etc/xdg/labwc/rc.xml");
        comments_ok(system).unwrap();
        // Com tudo o que o shell troca: margem, dock, faixa, monitores, botões.
        let g = DockGeometry { x: 1059, y: 1010, width: 443, height: 62 };
        let w = Wanted {
            margins: Some(Margins { bottom: 70, left: 0, right: 0 }),
            dock: Some(g),
            dock_trigger: Some(DockGeometry { y: 1078, height: 2, ..g }),
            primary: Some(("HDMI-A-1".into(), 0, 0)),
            backgrounds: vec![("DP-1".into(), 2560, 0)],
            window_theme: Some(("Kalango-Janelas".into(), "close,iconify,max:".into())),
            shortcuts: Some(crate::settings::shortcuts::Conf {
                changed: vec![("terminal".into(), "C-A-t".into()), ("record".into(), "W-r".into())],
                custom: vec![crate::settings::shortcuts::Custom {
                    key: "W-g".into(),
                    name: "GIMP".into(),
                    command: "sh -c 'gimp && echo <ok>'".into(),
                }],
            }),
            numlock: Some(true),
            pointer: Some(crate::settings::pointer::Conf {
                tap: Some(true),
                mouse_speed: Some(-0.5),
                ..Default::default()
            }),
        };
        let xml = build(system, &w).expect("build");
        // Mouse e touchpad: um só <libinput>, dentro do <labwc_config>.
        assert_eq!(xml.matches("<libinput>").count(), 1);
        assert!(xml.find("</libinput>").unwrap() < xml.find("</labwc_config>").unwrap());
        comments_ok(&xml).unwrap();
        comments_ok(TRIGGER_RULE).unwrap();
        assert!(xml.contains("kalango-dock-gatilho") && xml.contains("width=\"443\" height=\"2\""));
        // Atalhos: a tecla do terminal e a da gravação trocadas no próprio
        // atalho do sistema, e o próprio com o comando escapado.
        assert!(xml.contains("<keybind key=\"C-A-t\">\n      <action name=\"Execute\" command=\"kalango-terminal\" />"));
        assert!(!xml.contains("key=\"W-Return\"") && !xml.contains("key=\"C-S-A-r\""));
        assert!(xml.contains("command=\"sh -c 'gimp &amp;&amp; echo &lt;ok&gt;'\""));
    }

    #[test]
    fn captura_de_tela_no_rc_xml() {
        let system = include_str!("../../distro/config/includes.chroot/etc/xdg/labwc/rc.xml");
        // O do sistema já tem tudo: nada muda (sem cópia do usuário só por isso).
        assert_eq!(ensure_capture(system), system);
        // Um rc.xml de uma ISO antiga ganha os atalhos e a regra.
        let old = "<labwc_config>\n  <keyboard>\n  </keyboard>\n  <windowRules>\n  </windowRules>\n</labwc_config>\n";
        let xml = ensure_capture(old);
        comments_ok(&xml).unwrap();
        assert!(xml.contains("<keybind key=\"Print\">") && xml.contains("--captura=tela"));
        assert!(xml.contains("<windowRule identifier=\"kalango-captura\""));
        assert!(xml.contains("XF86AudioRaiseVolume") && xml.contains("kalango-midia brilho-menos"));
        assert_eq!(ensure_capture(&xml), xml);
    }

    #[test]
    fn posicao_da_janela_da_dock() {
        let xml = "<a/>\n<windowRule identifier=\"kalango-shell\"><action name=\"MoveTo\" x=\"1\" y=\"1\" /></windowRule>\n<windowRule identifier=\"kalango-dock\" fixedPosition=\"yes\">\n  <action name=\"ToggleAlwaysOnTop\"/>\n  <action name=\"ResizeTo\" width=\"1\" height=\"1\" />\n  <action name=\"MoveTo\" x=\"0\" y=\"0\" />\n</windowRule>";
        let g = DockGeometry { x: 450, y: 714, width: 466, height: 54 };
        let out = replace_dock_geometry(xml, g).unwrap();
        assert!(out.contains("<action name=\"ResizeTo\" width=\"466\" height=\"54\" />"));
        assert!(out.contains("<action name=\"MoveTo\" x=\"450\" y=\"714\" />\n</windowRule>"));
        // A outra regra fica igual.
        assert!(out.contains("kalango-shell\"><action name=\"MoveTo\" x=\"1\" y=\"1\" />"));
        assert!(replace_dock_geometry("<windowRule identifier=\"x\"></windowRule>", g).is_none());
    }

    #[test]
    fn monitores_no_rc_xml() {
        let xml = "<margin top=\"35\" bottom=\"70\" />\n<windowRules>\n<windowRule identifier=\"kalango-shell\">\n<action name=\"MoveToOutput\" output=\"\" />\n<action name=\"ToggleFullscreen\"/>\n</windowRule>\n<windowRule identifier=\"kalango-dock\"><action name=\"ResizeTo\" width=\"1\" height=\"1\" /><action name=\"MoveTo\" x=\"0\" y=\"0\" /></windowRule>\n</windowRules>";
        let w = Wanted {
            primary: Some(("HDMI-A-1".into(), 1366, 0)),
            backgrounds: vec![("eDP-1".into(), 0, 0)],
            ..Default::default()
        };
        let out = build(xml, &w).unwrap();
        assert!(out.contains("<margin output=\"HDMI-A-1\" top=\"35\""));
        assert!(out.contains("kalango-shell\">\n<action name=\"MoveToOutput\" output=\"HDMI-A-1\" />"));
        assert!(out.contains("<action name=\"MoveToOutput\" output=\"eDP-1\" />"));
        assert!(out.contains("<windowRule identifier=\"kalango-fundo-eDP-1\""));
        assert!(out.trim_end().ends_with("</windowRule>\n</windowRules>"));
        // Um monitor só: sem output na margem.
        let one = build(xml, &Wanted { primary: Some(("eDP-1".into(), 0, 0)), ..Default::default() }).unwrap();
        assert!(!one.contains("<margin output="));
    }

    #[test]
    fn regra_da_faixa_da_dock_escondida() {
        // rc.xml de uma ISO antiga (sem a regra): o shell acrescenta.
        let xml = "<windowRules>\n<windowRule identifier=\"kalango-dock\"><action name=\"ResizeTo\" width=\"1\" height=\"1\" /><action name=\"MoveTo\" x=\"0\" y=\"0\" /></windowRule>\n</windowRules>";
        let w = Wanted { dock_trigger: Some(DockGeometry { x: 450, y: 766, width: 466, height: 2 }), ..Wanted::default() };
        let out = build(xml, &w).unwrap();
        assert!(out.contains("identifier=\"kalango-dock-gatilho\""));
        assert!(out.contains("<action name=\"MoveTo\" x=\"450\" y=\"766\" />"));
        assert!(out.contains("<action name=\"ResizeTo\" width=\"466\" height=\"2\" />"));
        // A regra da dock continua igual e a da faixa não se repete.
        assert!(out.contains("identifier=\"kalango-dock\"><action name=\"ResizeTo\" width=\"1\""));
        assert_eq!(build(&out, &w).unwrap().matches("kalango-dock-gatilho\"").count(), 1);
        // O rc.xml do sistema (ISO nova) já tem a regra.
        let system = include_str!("../../distro/config/includes.chroot/etc/xdg/labwc/rc.xml");
        assert!(build(system, &w).unwrap().contains("x=\"450\" y=\"766\""));
    }

    #[test]
    fn menu_de_layouts_valido() {
        let xml = layouts_menu();
        assert!(xml.contains(MENU_MARK));
        assert!(xml.contains("<menu id=\"kalango-layouts\""));
        assert_eq!(xml.matches("SnapToRegion").count(), 6);
        assert!(xml.trim_end().ends_with("</openbox_menu>"));
    }

    const RC: &str = "<?xml version=\"1.0\"?>\n<labwc_config>\n  <margin top=\"35\" bottom=\"88\" />\n</labwc_config>\n";

    #[test]
    fn troca_as_margens_e_acrescenta_as_que_faltam() {
        let m = Margins { bottom: 0, left: 70, right: 0 };
        let xml = replace_margins(RC, m).unwrap();
        assert!(xml.contains("<margin right=\"0\" left=\"70\" top=\"35\" bottom=\"0\" />"));
        assert_eq!(margins_of(&xml), Some(m));
        assert_eq!(margins_of(RC), Some(Margins { bottom: 88, left: 0, right: 0 }));
        assert!(replace_margins("<labwc_config/>", m).is_none());
    }

    #[test]
    fn marca_depois_da_declaracao_xml() {
        let xml = with_mark(RC);
        assert!(xml.starts_with("<?xml version=\"1.0\"?>\n<!-- Gerado pelo kalango-shell"));
        assert!(xml.contains("<labwc_config>"));
        assert!(with_mark("<labwc_config/>").starts_with(MARK));
    }
}
