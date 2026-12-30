//! Shell gráfico do KalangOS (protótipo navegável em Rust + Slint).
//!
//! A UI declarativa fica em `ui/*.slint` (compilada pelo `build.rs`); este
//! crate liga a UI aos serviços do sistema, em quatro pastas:
//! - [`common`]: relógio, idioma e uso de CPU/bateria;
//! - [`launcher`]: menu de apps, apps instalados e arquivos recentes;
//! - [`shell`]: a sessão (processos do shell, login, dock, barra, Alt+Tab,
//!   monitores, papel de parede e ajustes do labwc);
//! - [`settings`]: o que fica por trás das páginas das Configurações.
//!
//! A lógica fica na biblioteca (e não no `main.rs`) para poder ser reusada
//! por testes e por ferramentas como um gerador de capturas das telas.

pub mod common;
pub mod launcher;
pub mod settings;
pub mod shell;
pub mod tools;

use common::{clock, i18n, system};
use launcher::apps;
use settings::{appearance, bluetooth, device, displays, netconfig, power, printers, region, sharing, terminal, users};
#[cfg(target_os = "linux")]
use shell::{switcher, taskbar, workspaces};
use shell::{dock, outputs, session, usb, wallpaper};

pub use shell::session::Mode;

// Tipos gerados pelo build.rs (AppWindow, Shell, Theme, Apps...).
slint::include_modules!();

/// Identificador da janela do shell no Wayland (`app_id` do xdg-shell).
///
/// Deve bater com o `identifier` das regras em
/// `distro/config/includes.chroot/etc/xdg/labwc/rc.xml`.
pub const APP_ID: &str = "kalango-shell";

/// Cria a janela da área de trabalho já ligada aos serviços.
///
/// Os timers devolvidos precisam ficar vivos enquanto a janela roda.
pub fn build() -> Result<(AppWindow, Vec<slint::Timer>), slint::PlatformError> {
    build_mode(Mode::Desktop)
}

/// Cria a janela de um modo do shell (área de trabalho, menu ou Configurações).
///
/// Os timers devolvidos precisam ficar vivos enquanto a janela roda.
pub fn build_mode(mode: Mode) -> Result<(AppWindow, Vec<slint::Timer>), slint::PlatformError> {
    // app_id Wayland: o labwc usa esse nome nas regras de janela da ISO.
    // Precisa vir depois de criar a janela (que inicializa a plataforma do
    // Slint) e antes de mostrá-la (quando a janela nativa é criada).
    let ui = AppWindow::new()?;
    // Janela de fundo: um app_id por monitor (as regras do labwc são por saída).
    let fundo = session::fundo_from_args(std::env::args()).filter(|_| mode == Mode::Fundo);
    match &fundo {
        Some((name, _)) => slint::set_xdg_app_id(session::fundo_app_id(name))?,
        None => slint::set_xdg_app_id(mode.app_id())?,
    }
    // Idioma da interface (inglês ou português, pelo LANG do ambiente).
    i18n::apply();
    let shell = ui.global::<Shell>();

    // Protótipo: qualquer senha não vazia entra. No sistema real a
    // autenticação será via PAM, pelo greetd.
    shell.on_try_login(|password| !password.is_empty());

    let native = session::is_native();
    apps::install(
        &ui,
        mode == Mode::Launcher && native,
        native && !matches!(mode, Mode::Greeter | Mode::QuickSettings | Mode::Fundo),
    );
    let mut timers = vec![clock::start(&ui), system::start(&ui)];
    timers.extend(session::install(&ui, mode));
    timers.extend(appearance::install(&ui, mode));
    timers.extend(device::install(&ui, mode));
    timers.extend(bluetooth::install(&ui, mode));
    timers.extend(netconfig::install(&ui, mode));
    displays::install(&ui, mode);
    region::install(&ui, mode);
    timers.extend(crate::settings::datetime::install(&ui, mode));
    timers.extend(crate::settings::datetime::install_auto(mode));
    timers.extend(crate::shell::numlock::install(mode));
    sharing::install(&ui, mode);
    timers.extend(crate::settings::firewall::install(&ui, mode));
    timers.extend(crate::settings::shortcuts::install(&ui, mode));
    timers.extend(crate::settings::pointer::install(&ui, mode));
    #[cfg(target_os = "linux")]
    timers.extend(settings::devices::install(&ui, mode));
    #[cfg(target_os = "linux")]
    timers.extend(shell::trash::install(&ui, mode));
    #[cfg(target_os = "linux")]
    timers.extend(shell::desktop_icons::install(&ui, mode));
    terminal::install(&ui, mode);
    usb::install(&ui, mode);
    #[cfg(target_os = "linux")]
    workspaces::install(&ui, mode);
    timers.extend(wallpaper::install(&ui, mode));
    // Monitores antes da dock: ela se posiciona no monitor principal.
    timers.extend(outputs::install(&ui, mode));
    if let Some((name, number)) = &fundo {
        timers.extend(outputs::install_background(&ui, name, *number));
    }
    timers.extend(dock::install(&ui, mode));
    #[cfg(target_os = "linux")]
    {
        timers.extend(taskbar::install(&ui, mode));
        timers.extend(shell::capture::install_desktop(&ui, mode));
        // O Alt+Tab fica aberto a sessão toda (guarda a ordem das janelas).
        if mode == Mode::Desktop && native {
            switcher::spawn_background();
        }
    }
    timers.extend(power::install(&ui, mode));
    if mode == Mode::Desktop && native {
        shell::thunar::ensure_actions();
        crate::settings::terminal::ensure_palette();
        shell::integrity::start();
        shell::firewall::start();
        shell::update::start();
        #[cfg(target_os = "linux")]
        shell::devices::start();
        // Já ao entrar: a ativação do D-Bus também o abriria na primeira
        // notificação, mas assim nenhum outro servidor instalado pega o nome.
        shell::notifications::spawn_server();
    }
    users::install(&ui, mode);
    shell::calendar::install(&ui, mode);
    timers.extend(shell::notifications::install(&ui, mode));
    settings::updates::install_page(&ui, mode);
    timers.extend(printers::install(&ui, mode));
    Ok((ui, timers))
}

/// Renderer do Slint a usar, a partir de `$SLINT_BACKEND` e `$KALANGO_RENDERER`.
///
/// O padrão é o de software: o shell é quase todo parado, e ele redesenha só
/// o que mudou, sem carregar o Mesa. Medido numa VM de 2 GB, a área de
/// trabalho foi de 192 MB (OpenGL pelo llvmpipe, que traz o LLVM inteiro) para
/// 31 MB, e de 1,4 s para 0,08 s de CPU a cada 30 s parada.
/// O menu de apps e o painel rápido são a exceção: são janelas transparentes
/// por cima dos apps, e o renderer de software no Wayland não tem canal alfa
/// (o fundo ficaria preto); como ficam abertos pouco tempo, usam o OpenGL.
/// Com placa de vídeo de verdade ([`dock::hardware_gl`]: Intel, AMD,
/// NVIDIA), tudo usa o OpenGL, que nela é barato e rola sem engasgar.
/// `KALANGO_RENDERER=gl` ou `=software` força um dos dois em tudo. Com
/// `$SLINT_BACKEND` definido, vale a escolha dele (`None`).
pub fn renderer_for(
    mode: Mode,
    slint_backend: Option<&str>,
    kalango_renderer: Option<&str>,
    hardware_gl: bool,
) -> Option<&'static str> {
    if slint_backend.is_some_and(|b| !b.is_empty()) {
        return None;
    }
    match kalango_renderer {
        Some("gl") | Some("femtovg") => Some("femtovg"),
        Some("software") => Some("software"),
        // Com placa de vídeo de verdade o OpenGL é barato e rola liso (a
        // página Aparência, alta, travava no renderer de software).
        _ if hardware_gl => Some("femtovg"),
        // A dock em janela própria só abre com placa de vídeo (src/shell/dock.rs).
        _ if matches!(mode, Mode::Launcher | Mode::QuickSettings | Mode::Calendar | Mode::Dock | Mode::DockTrigger | Mode::Switcher | Mode::DockMenu | Mode::Capture) => {
            Some("femtovg")
        }
        _ => Some("software"),
    }
}

/// Renderer escolhido por [`select_renderer`] (`None` = o padrão do Slint).
static RENDERER: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// A janela pode ter partes transparentes: o renderer de software no
/// Wayland não tem alfa (o transparente sai preto).
fn window_has_alpha() -> bool {
    RENDERER.get().is_some_and(|r| *r == "femtovg")
}

/// Aplica a escolha de [`renderer_for`] (só no backend winit; o `kms` desenha
/// direto na tela e escolhe sozinho).
pub(crate) fn select_renderer(mode: Mode) {
    if cfg!(feature = "kms") {
        return;
    }
    let backend = std::env::var("SLINT_BACKEND").ok();
    let wanted = std::env::var("KALANGO_RENDERER").ok();
    let Some(renderer) = renderer_for(mode, backend.as_deref(), wanted.as_deref(), dock::hardware_gl()) else {
        return;
    };
    let _ = RENDERER.set(renderer);
    if let Err(err) = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(renderer.into())
        .select()
    {
        eprintln!("kalango-shell: renderer {renderer} indisponível ({err}); usando o padrão do Slint");
    }
}

/// Moldura própria das Configurações (ui/components/window_frame.slint): o
/// labwc não decora a janela (regra serverDecoration="no"), e a barra de
/// título, os botões e as bordas de redimensionar fazem o que ele faria, pelo
/// winit. Os cantos só são redondos com transparência (OpenGL); maximizada,
/// retos. O timer devolvido acompanha o maximizar.
fn install_window_frame(ui: &AppWindow) -> slint::Timer {
    use slint::winit_030::winit::window::ResizeDirection;
    use slint::winit_030::WinitWindowAccessor;

    let shell = ui.global::<Shell>();
    shell.set_own_titlebar(true);
    shell.set_rounded_window(window_has_alpha());
    ui.window().with_winit_window(|w| w.set_decorations(false));

    // Depois de entregar o arraste ao labwc, a janela não recebe mais o
    // "botão solto" (o compositor fica com o mouse até o fim): sem avisar o
    // Slint, a borda ficava "apertada", o cursor de redimensionar não saía e
    // os cliques seguintes iam todos para ela (os botões não respondiam).
    // O aviso vai na próxima volta do laço de eventos: mandado dentro do
    // tratamento do clique, o Slint terminava o clique depois e a borda
    // voltava a ficar "apertada".
    fn release_pointer(ui: &AppWindow) {
        let weak = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            use slint::platform::{PointerEventButton, WindowEvent};
            let Some(ui) = weak.upgrade() else { return };
            let away = slint::LogicalPosition::new(-1.0, -1.0);
            ui.window().dispatch_event(WindowEvent::PointerReleased { position: away, button: PointerEventButton::Left });
            ui.window().dispatch_event(WindowEvent::PointerExited);
        });
    }

    let weak = ui.as_weak();
    shell.on_window_drag(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().with_winit_window(|w| {
                let _ = w.drag_window();
            });
            release_pointer(&ui);
        }
    });
    let weak = ui.as_weak();
    shell.on_window_resize(move |edge| {
        let dir = match edge {
            0 => ResizeDirection::North,
            1 => ResizeDirection::South,
            2 => ResizeDirection::West,
            3 => ResizeDirection::East,
            4 => ResizeDirection::NorthWest,
            5 => ResizeDirection::NorthEast,
            6 => ResizeDirection::SouthWest,
            _ => ResizeDirection::SouthEast,
        };
        if let Some(ui) = weak.upgrade() {
            ui.window().with_winit_window(|w| {
                let _ = w.drag_resize_window(dir);
            });
            release_pointer(&ui);
        }
    });
    let weak = ui.as_weak();
    shell.on_window_minimize(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_minimized(true);
        }
    });
    let weak = ui.as_weak();
    shell.on_window_toggle_maximize(move || {
        if let Some(ui) = weak.upgrade() {
            let max = ui.window().is_maximized();
            ui.window().set_maximized(!max);
        }
    });

    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(250), move || {
        if let Some(ui) = weak.upgrade() {
            let max = ui.window().is_maximized() || ui.window().is_fullscreen();
            let shell = ui.global::<Shell>();
            if shell.get_window_maximized() != max {
                shell.set_window_maximized(max);
            }
        }
    });
    timer
}

/// Abre a janela do modo pedido nos argumentos e roda até ela ser fechada.
pub fn run() -> Result<(), slint::PlatformError> {
    // "Definir como papel de parede" (Abrir com, no Thunar): sem janela.
    if let Some(file) = wallpaper::file_from_args(std::env::args()) {
        if let Err(err) = wallpaper::run_cli(&file) {
            eprintln!("kalango-shell: papel de parede {file}: {err}");
            std::process::exit(1);
        }
        return Ok(());
    }
    // Tela de login: Num Lock da conta padrão na config do greeter, antes de
    // o labwc dele abrir (src/shell/greeter.rs).
    if let Some(dir) = shell::greeter::numlock_dir_from_args(std::env::args()) {
        shell::greeter::prepare_numlock(&dir);
        return Ok(());
    }
    // Aviso flutuante das teclas de volume/brilho: sem janela do winit
    // (camada do Wayland desenhada pelo renderer de software; src/shell/osd.rs).
    #[cfg(target_os = "linux")]
    if let Some(request) = shell::osd::request_from_args(std::env::args()) {
        shell::osd::run(&request);
        return Ok(());
    }
    // Servidor de notificações: sem janela do winit (balões numa camada do
    // Wayland; src/shell/notifications/).
    #[cfg(target_os = "linux")]
    if std::env::args().any(|a| a == shell::notifications::SERVER_ARG) {
        shell::notifications::server::run();
        return Ok(());
    }
    // Dispositivos: serviço que atende os celulares e "Enviar para um
    // aparelho" do Thunar, os dois sem janela própria (src/shell/devices.rs).
    #[cfg(target_os = "linux")]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.iter().any(|a| a == shell::devices::SERVICE_ARG) {
            shell::devices::run();
            return Ok(());
        }
        if args.get(1).is_some_and(|a| a == shell::devices::SEND_ARG) {
            shell::devices::send_cli(&args[2..]);
            return Ok(());
        }
        if args.iter().any(|a| a == shell::devices::STOP_ARG) {
            shell::devices::stop_screen();
            return Ok(());
        }
        // Janela com a tela de um aparelho (src/shell/screen_view.rs).
        if let Some(device) = args.iter().find_map(|a| a.strip_prefix(shell::screen_view::VIEW_ARG)) {
            return shell::screen_view::run(device);
        }
    }
    let mode = Mode::from_args(std::env::args());
    // Alt+Tab: o atalho só manda o pedido ao processo aberto (rápido, sem
    // abrir janela); ver src/shell/switcher.rs.
    #[cfg(target_os = "linux")]
    if mode == Mode::Switcher {
        return switcher::run();
    }
    // Captura de tela: parar a gravação, Shift+Print e Ctrl+Shift+Alt+R não
    // abrem janela (src/shell/capture.rs).
    #[cfg(target_os = "linux")]
    if mode == Mode::Capture {
        if let Some(action) = shell::capture::action_from_args(std::env::args()) {
            if shell::capture::run_without_window(action) {
                return Ok(());
            }
        }
    }
    select_renderer(mode);
    let page = session::page_from_args(std::env::args());
    // Super com o menu aberto: o novo processo fecha o antigo e sai.
    // Configurações já abertas: pede a página a elas e as traz para a frente.
    if !session::claim_instance(mode) {
        if let (Mode::Settings, Some(page)) = (mode, page) {
            session::request_page(page);
        }
        if matches!(mode, Mode::Settings | Mode::Calculator) {
            session::raise(mode);
        }
        return Ok(());
    }
    let (ui, mut timers) = build_mode(mode)?;
    if let (Mode::Dock | Mode::DockTrigger, Some((w, h))) = (mode, session::strip_from_args(std::env::args())) {
        let shell = ui.global::<Shell>();
        shell.set_dock_strip_width(w as f32);
        shell.set_dock_strip_height(h as f32);
        // Diagnóstico (KALANGO_DEBUG_DOCK=1): tamanho que a janela recebeu.
        if std::env::var_os("KALANGO_DEBUG_DOCK").is_some() {
            let weak = ui.as_weak();
            let t = slint::Timer::default();
            t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(1), move || {
                if let Some(ui) = weak.upgrade() {
                    let s = ui.window().size();
                    eprintln!("dock: janela {}x{} escala {}", s.width, s.height, ui.window().scale_factor());
                }
            });
            timers.push(t);
        }
    }
    // Dock escondida: a faixa abre a dock; a dock aberta por ela some sozinha.
    if mode == Mode::DockTrigger {
        timers.extend(dock::install_trigger(&ui));
    }
    if mode == Mode::Dock && session::hides_on_leave(std::env::args()) {
        timers.extend(dock::install_autohide(&ui));
    }
    // Menu de apps e painel rápido: já no tamanho da tela (ver
    // `outputs::primary_size`).
    if matches!(mode, Mode::Launcher | Mode::QuickSettings | Mode::Calendar | Mode::DockMenu | Mode::Capture) && session::is_native() {
        if let Some((w, h)) = outputs::primary_size() {
            ui.window().set_size(slint::LogicalSize::new(w as f32, h as f32));
        }
    }
    if mode == Mode::Settings {
        if let Some(page) = page {
            ui.set_settings_page(page);
        }
        timers.extend(session::watch_page_requests(&ui));
    }
    if mode == Mode::Calculator {
        tools::calculator::install(&ui);
    }
    #[cfg(target_os = "linux")]
    if mode == Mode::Capture {
        shell::capture::install(&ui);
        // A janela some antes da foto: com o `run()`, o Slint sai ao esconder
        // a última janela e a captura nunca acontecia. Aqui o laço só termina
        // pelo `quit_event_loop` do fim da captura (ou pelo Esc).
        ui.show()?;
        return slint::run_event_loop_until_quit();
    }
    if matches!(mode, Mode::Settings | Mode::Calculator) && session::is_native() {
        timers.push(install_window_frame(&ui));
    }
    ui.run()
}

#[cfg(test)]
mod tests {
    use super::{renderer_for, Mode};

    #[test]
    fn renderer_de_software_por_padrao() {
        assert_eq!(renderer_for(Mode::Desktop, None, None, false), Some("software"));
        assert_eq!(renderer_for(Mode::Settings, Some(""), Some("outro"), false), Some("software"));
        assert_eq!(renderer_for(Mode::Desktop, None, Some("gl"), false), Some("femtovg"));
        assert_eq!(renderer_for(Mode::Desktop, Some("winit-femtovg"), None, false), None);
    }

    #[test]
    fn com_placa_de_video_tudo_usa_opengl() {
        assert_eq!(renderer_for(Mode::Settings, None, None, true), Some("femtovg"));
        assert_eq!(renderer_for(Mode::Desktop, None, Some("software"), true), Some("software"));
    }

    #[test]
    fn menu_transparente_usa_opengl() {
        assert_eq!(renderer_for(Mode::Launcher, None, None, false), Some("femtovg"));
        assert_eq!(renderer_for(Mode::QuickSettings, None, None, false), Some("femtovg"));
        assert_eq!(renderer_for(Mode::Launcher, None, Some("software"), false), Some("software"));
    }
}
