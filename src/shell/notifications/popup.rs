//! Os balões das notificações: uma camada do Wayland (`zwlr_layer_shell_v1`)
//! no canto de cima à direita, logo abaixo da barra, como no Ubuntu.
//!
//! Como o aviso de volume (`src/shell/osd.rs`), sem o winit (que não cria
//! camadas): o Slint desenha com o renderer de software numa plataforma
//! própria e os pixels vão para um buffer de memória compartilhada. A
//! diferença é que aqui há clique: o `wl_pointer` vira eventos do Slint
//! (`dispatch_event`), e o ponteiro do mouse é pedido pelo `cursor-shape-v1`.
//!
//! A camada fica no nível "Top": por cima das janelas, mas atrás de app em
//! tela cheia (jogo, vídeo) e da tela de bloqueio, que não deve mostrar o
//! conteúdo das notificações. Notificação crítica sobe para "Overlay".
//! Não pega o teclado: quem está digitando continua digitando.
//!
//! Os eventos do Wayland são lidos por uma thread que só espera o socket
//! (`poll`) e avisa a thread principal ([`Msg::Wayland`]); quem trata é a
//! principal, a única que mexe no Slint.

use std::cell::RefCell;
use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::cursor_shape::v1::client::{wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use super::server::Msg;
use super::Notice;
use crate::{NotificationPopupView, Notifications, Theme, ThemeMode};

/// Largura dos balões (a do `NotificationPopupView`).
const W: u32 = 380;
/// Altura máxima da pilha de balões (três balões cheios cabem).
const MAX_H: u32 = 760;
/// Distância da borda direita e da barra.
const MARGIN: i32 = 10;

/// Plataforma do Slint só com a janela de software dos balões.
struct Platform(Rc<MinimalSoftwareWindow>);

impl slint::platform::Platform for Platform {
    fn create_window_adapter(&self) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

/// Evento do mouse sobre os balões, guardado até a thread principal tratar.
enum PointerEvent {
    Enter(f64, f64),
    Leave,
    Motion(f64, f64),
    Button(u32, bool),
    Axis(f64, f64),
}

/// Estado da conexão Wayland.
#[derive(Default)]
struct Wl {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    layer_shell: Option<(zwlr_layer_shell_v1::ZwlrLayerShellV1, u32)>,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    cursor_shape: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    cursor_device: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    /// Superfície dos balões (para saber se o ponteiro entrou nela).
    surface: Option<wl_surface::WlSurface>,
    /// O compositor já mandou o `configure` do tamanho atual (pode desenhar).
    ready: bool,
    /// Chegou um `configure`: precisa anexar um buffer mesmo sem mudança no desenho.
    needs_attach: bool,
    closed: bool,
    inside: bool,
    events: Vec<PointerEvent>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for Wl {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, version.min(4), qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "wl_seat" if state.seat.is_none() => state.seat = Some(registry.bind(name, version.min(5), qh, ())),
                "zwlr_layer_shell_v1" => {
                    let v = version.min(4);
                    state.layer_shell = Some((registry.bind(name, v, qh, ()), v));
                }
                "wp_cursor_shape_manager_v1" => state.cursor_shape = Some(registry.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Wl {
    fn event(state: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                let pointer = seat.get_pointer(qh, ());
                if let Some(manager) = &state.cursor_shape {
                    state.cursor_device = Some(manager.get_pointer(&pointer, qh, ()));
                }
                state.pointer = Some(pointer);
            } else if !caps.contains(wl_seat::Capability::Pointer) {
                // O último mouse saiu (USB tirado, mouse virtual do celular): o
                // ponteiro antigo não serve quando outro aparecer.
                if let Some(device) = state.cursor_device.take() {
                    device.destroy();
                }
                if let Some(pointer) = state.pointer.take() {
                    if pointer.version() >= 3 {
                        pointer.release();
                    }
                }
                if std::mem::take(&mut state.inside) {
                    state.events.push(PointerEvent::Leave);
                }
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Wl {
    fn event(state: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_pointer::Event::Enter { serial, surface, surface_x, surface_y } => {
                if state.surface.as_ref() != Some(&surface) {
                    return;
                }
                state.inside = true;
                // Sem isso o ponteiro fica com a última forma (ou some) em cima dos balões.
                if let Some(device) = &state.cursor_device {
                    device.set_shape(serial, wp_cursor_shape_device_v1::Shape::Default);
                }
                state.events.push(PointerEvent::Enter(surface_x, surface_y));
            }
            wl_pointer::Event::Leave { .. } if state.inside => {
                state.inside = false;
                state.events.push(PointerEvent::Leave);
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } if state.inside => {
                state.events.push(PointerEvent::Motion(surface_x, surface_y));
            }
            wl_pointer::Event::Button { button, state: WEnum::Value(s), .. } if state.inside => {
                state.events.push(PointerEvent::Button(button, s == wl_pointer::ButtonState::Pressed));
            }
            wl_pointer::Event::Axis { axis: WEnum::Value(axis), value, .. } if state.inside => {
                let (dx, dy) = if axis == wl_pointer::Axis::HorizontalScroll { (value, 0.0) } else { (0.0, value) };
                state.events.push(PointerEvent::Axis(dx, dy));
            }
            _ => {}
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for Wl {
    fn event(state: &mut Self, surface: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, event: zwlr_layer_surface_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                surface.ack_configure(serial);
                state.ready = true;
                state.needs_attach = true;
            }
            zwlr_layer_surface_v1::Event::Closed => state.surface = None,
            _ => {}
        }
    }
}

delegate_noop!(Wl: ignore wl_compositor::WlCompositor);
delegate_noop!(Wl: ignore wl_surface::WlSurface);
delegate_noop!(Wl: ignore wl_shm::WlShm);
delegate_noop!(Wl: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Wl: ignore wl_buffer::WlBuffer);
delegate_noop!(Wl: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);
delegate_noop!(Wl: ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(Wl: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

/// Camada na tela: superfície, camada e o nível atual.
struct Shown {
    surface: wl_surface::WlSurface,
    layer: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
    overlay: bool,
    /// Altura pedida ao compositor.
    height: u32,
}

/// Os balões.
pub struct Popup {
    conn: Connection,
    queue: EventQueue<Wl>,
    wl: Wl,
    window: Rc<MinimalSoftwareWindow>,
    view: NotificationPopupView,
    /// Memória compartilhada: dois buffers do tamanho máximo, alternados.
    file: File,
    pool: wl_shm_pool::WlShmPool,
    buffers: Option<(u32, [wl_buffer::WlBuffer; 2])>,
    next: usize,
    shown: Option<Shown>,
    pixels: Vec<PremultipliedRgbaColor>,
    /// Pedidos feitos nos balões (id, ação; `None` = fechar), tratados pelo servidor.
    requests: Rc<RefCell<Vec<(u32, Option<String>)>>>,
    position: LogicalPosition,
    failed: bool,
}

/// Aplica destaque e tema do `aparencia.conf` aos balões.
fn apply_look(view: &NotificationPopupView) {
    let text = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .and_then(|base| std::fs::read_to_string(base.join("kalango/aparencia.conf")).ok())
        .unwrap_or_default();
    let get = |key: &str| {
        text.lines().find_map(|l| l.trim().strip_prefix(key).and_then(|r| r.strip_prefix('='))).map(str::trim)
    };
    let theme = view.global::<Theme>();
    theme.set_accent_index(get("destaque").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0).clamp(0, 5));
    theme.set_mode(match get("tema") {
        Some("claro") => ThemeMode::Light,
        Some("oled") => ThemeMode::Oled,
        _ => ThemeMode::Glass,
    });
}

impl Popup {
    /// Conecta ao compositor e abre a thread que espera os eventos dele.
    /// `None` sem Wayland ou sem layer-shell.
    pub fn new(wake: Sender<Msg>) -> Option<Popup> {
        let conn = Connection::connect_to_env().ok()?;
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        conn.display().get_registry(&qh, ());
        let mut wl = Wl::default();
        queue.roundtrip(&mut wl).ok()?;
        // Segunda volta: as capacidades do teclado/mouse chegam depois do bind.
        queue.roundtrip(&mut wl).ok()?;
        let shm = wl.shm.clone()?;
        wl.compositor.as_ref()?;
        wl.layer_shell.as_ref()?;

        // Memória compartilhada: um arquivo apagado logo depois de aberto.
        let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
        let path = dir.join(format!("kalango-notificacoes-{}.shm", std::process::id()));
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).ok()?;
        let _ = std::fs::remove_file(&path);
        let size = (W * MAX_H * 4) as i32;
        file.set_len(2 * size as u64).ok()?;
        let pool = shm.create_pool(file.as_fd(), 2 * size, &qh, ());

        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Platform(window.clone()))).ok()?;
        crate::common::i18n::apply();
        window.set_size(slint::PhysicalSize::new(W, 100));
        let view = NotificationPopupView::new().ok()?;
        view.show().ok()?;
        let requests: Rc<RefCell<Vec<(u32, Option<String>)>>> = Rc::default();
        let n = view.global::<Notifications>();
        let r = requests.clone();
        n.on_invoke(move |id, action| r.borrow_mut().push((id as u32, Some(action.to_string()))));
        let r = requests.clone();
        n.on_dismiss(move |id| r.borrow_mut().push((id as u32, None)));

        // Thread que só espera o socket e acorda a principal.
        let reader = conn.clone();
        std::thread::spawn(move || loop {
            let Some(guard) = reader.prepare_read() else {
                // Eventos já lidos esperando a principal: dá tempo a ela.
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            let ready = {
                use rustix::event::{poll, PollFd, PollFlags};
                let fd = guard.connection_fd();
                let mut fds = [PollFd::new(&fd, PollFlags::IN | PollFlags::ERR | PollFlags::HUP)];
                poll(&mut fds, None).is_ok()
            };
            if !ready {
                continue;
            }
            let ok = match guard.read() {
                Ok(_) => true,
                Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => true,
                Err(_) => false,
            };
            if wake.send(Msg::Wayland).is_err() || !ok {
                break;
            }
        });

        Some(Popup {
            conn,
            queue,
            wl,
            window,
            view,
            file,
            pool,
            buffers: None,
            next: 0,
            shown: None,
            pixels: Vec::new(),
            requests,
            position: LogicalPosition::new(0.0, 0.0),
            failed: false,
        })
    }

    /// O mouse está em cima dos balões (o tempo deles para de correr).
    pub fn hovered(&self) -> bool {
        self.wl.inside && self.shown.is_some()
    }

    /// A conexão com o compositor caiu (fim da sessão).
    pub fn closed(&self) -> bool {
        self.failed || self.wl.closed
    }

    /// Mostra estes balões (a mais nova primeiro); lista vazia esconde.
    pub fn show(&mut self, list: &[Notice]) {
        if list.is_empty() {
            self.hide();
            return;
        }
        apply_look(&self.view);
        self.view.global::<Notifications>().set_items(super::items_model(list));
        // O Slint só cria os itens da lista ao tratar um evento ou ao desenhar: sem
        // isto a altura lida seria a da lista anterior (0 no primeiro balão).
        self.window.dispatch_event(if self.wl.inside {
            WindowEvent::PointerMoved { position: self.position }
        } else {
            WindowEvent::PointerExited
        });
        let height = (self.view.get_content_height().ceil() as u32).clamp(1, MAX_H);
        let overlay = list.iter().any(|n| n.critical);
        let qh = self.queue.handle();

        // Nível mudou e o compositor não troca na hora (layer-shell < 2): recria.
        let can_switch = self.wl.layer_shell.as_ref().is_some_and(|(_, v)| *v >= 2);
        if self.shown.as_ref().is_some_and(|s| s.overlay != overlay && !can_switch) {
            self.hide();
        }
        match &mut self.shown {
            Some(shown) => {
                if shown.overlay != overlay {
                    shown.layer.set_layer(if overlay { zwlr_layer_shell_v1::Layer::Overlay } else { zwlr_layer_shell_v1::Layer::Top });
                    shown.overlay = overlay;
                }
                if shown.height != height {
                    // Tamanho novo: espera o `configure` dele antes de desenhar.
                    shown.layer.set_size(W, height);
                    shown.height = height;
                    shown.surface.commit();
                    self.wl.ready = false;
                }
            }
            None => {
                let (Some(compositor), Some((layer_shell, _))) = (self.wl.compositor.clone(), self.wl.layer_shell.clone()) else {
                    return;
                };
                let surface = compositor.create_surface(&qh, ());
                let layer = layer_shell.get_layer_surface(
                    &surface,
                    None,
                    if overlay { zwlr_layer_shell_v1::Layer::Overlay } else { zwlr_layer_shell_v1::Layer::Top },
                    "kalango-notificacoes".into(),
                    &qh,
                    (),
                );
                layer.set_size(W, height);
                layer.set_anchor(zwlr_layer_surface_v1::Anchor::Top | zwlr_layer_surface_v1::Anchor::Right);
                // Abaixo da barra (35 px), que fica sempre em cima.
                layer.set_margin(35 + MARGIN, MARGIN, 0, 0);
                layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
                layer.set_exclusive_zone(0);
                surface.commit();
                self.wl.ready = false;
                self.wl.surface = Some(surface.clone());
                self.shown = Some(Shown { surface, layer, overlay, height });
            }
        }
        self.window.set_size(slint::PhysicalSize::new(W, height));
        self.window.request_redraw();
        self.draw();
        self.flush();
    }

    /// Tira os balões da tela.
    pub fn hide(&mut self) {
        if let Some(shown) = self.shown.take() {
            shown.layer.destroy();
            shown.surface.destroy();
        }
        self.wl.surface = None;
        self.wl.inside = false;
        self.flush();
    }

    /// Trata o que chegou do compositor (configure, mouse) e devolve os
    /// pedidos feitos nos balões: (id, ação) ou (id, `None`) = fechar.
    pub fn dispatch(&mut self) -> Vec<(u32, Option<String>)> {
        if self.queue.dispatch_pending(&mut self.wl).is_err() {
            self.failed = true;
            return Vec::new();
        }
        if self.wl.surface.is_none() && self.shown.is_some() {
            // O compositor fechou a camada (monitor desligado...): esquece.
            self.shown = None;
        }
        let events = std::mem::take(&mut self.wl.events);
        for ev in events {
            let event = match ev {
                PointerEvent::Enter(x, y) | PointerEvent::Motion(x, y) => {
                    self.position = LogicalPosition::new(x as f32, y as f32);
                    WindowEvent::PointerMoved { position: self.position }
                }
                PointerEvent::Leave => WindowEvent::PointerExited,
                PointerEvent::Button(code, pressed) => {
                    let button = match code {
                        0x110 => PointerEventButton::Left,
                        0x111 => PointerEventButton::Right,
                        0x112 => PointerEventButton::Middle,
                        _ => PointerEventButton::Other,
                    };
                    if pressed {
                        WindowEvent::PointerPressed { position: self.position, button }
                    } else {
                        WindowEvent::PointerReleased { position: self.position, button }
                    }
                }
                PointerEvent::Axis(dx, dy) => {
                    WindowEvent::PointerScrolled { position: self.position, delta_x: -dx as f32, delta_y: -dy as f32 }
                }
            };
            self.window.dispatch_event(event);
        }
        self.draw();
        self.flush();
        std::mem::take(&mut *self.requests.borrow_mut())
    }

    /// Desenha (se algo mudou e o compositor já deu o tamanho) e entrega o buffer.
    fn draw(&mut self) {
        let Some(shown) = &self.shown else { return };
        if !self.wl.ready {
            return;
        }
        let height = shown.height;
        slint::platform::update_timers_and_animations();
        let len = (W * height) as usize;
        if self.pixels.len() != len {
            self.pixels = vec![PremultipliedRgbaColor::default(); len];
            self.window.request_redraw();
        }
        let pixels = &mut self.pixels;
        let drew = self.window.draw_if_needed(|renderer| {
            renderer.render(pixels, W as usize);
        });
        // Nada mudou e o compositor não pediu buffer: não manda de novo.
        if !drew && !self.wl.needs_attach {
            return;
        }
        self.wl.needs_attach = false;
        // ARGB8888 em little-endian = bytes B, G, R, A (já multiplicados pelo alfa).
        let bytes: Vec<u8> = self.pixels.iter().flat_map(|p| [p.blue, p.green, p.red, p.alpha]).collect();
        let slot = (W * MAX_H * 4) as u64;
        if self.file.write_all_at(&bytes, self.next as u64 * slot).is_err() {
            return;
        }
        if self.buffers.as_ref().is_none_or(|(h, _)| *h != height) {
            if let Some((_, old)) = self.buffers.take() {
                old.iter().for_each(|b| b.destroy());
            }
            let qh = self.queue.handle();
            let make = |i: i32| {
                self.pool.create_buffer(i * slot as i32, W as i32, height as i32, (W * 4) as i32, wl_shm::Format::Argb8888, &qh, ())
            };
            self.buffers = Some((height, [make(0), make(1)]));
        }
        let Some((_, buffers)) = &self.buffers else { return };
        let Some(shown) = &self.shown else { return };
        shown.surface.attach(Some(&buffers[self.next]), 0, 0);
        shown.surface.damage_buffer(0, 0, W as i32, height as i32);
        shown.surface.commit();
        self.next = 1 - self.next;
    }

    fn flush(&mut self) {
        if self.conn.flush().is_err() {
            self.failed = true;
        }
    }
}
