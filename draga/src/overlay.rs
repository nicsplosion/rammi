//! The full-screen layer-shell overlay.
//!
//! The overlay is one layer surface covering the output, filled by a 1×1 dim pixel scaled up
//! with wp_viewporter, so it costs nothing to show. The marks and the instruction popup are
//! subsurfaces: moving only repositions them, and only a resize or a changed readout redraws.
//! Covering the whole output means every pointer event arrives in output coordinates, and the
//! implicit grab keeps them coming even past the output's edge.

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_dispatch2, delegate_registry,
    dispatch2::Dispatch2,
    output::{OutputHandler, OutputState},
    reexports::{
        client::{
            Connection, Proxy, QueueHandle,
            globals::registry_queue_init,
            protocol::{
                wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_subsurface, wl_surface,
            },
        },
        protocols::wp::{
            fractional_scale::v1::client::{
                wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
                wp_fractional_scale_v1::{self, WpFractionalScaleV1},
            },
            viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{
            BTN_LEFT, BTN_RIGHT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler,
            ThemeSpec, ThemedPointer,
        },
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
    subcompositor::SubcompositorState,
};

use crate::geom::{self, Corner, Guides, Limits, Rect};
use crate::marks::{self, MARGIN, RING_RADIUS, Rgb};
use crate::popup::{Line, Text};

pub struct Options {
    pub output: Option<String>,
    pub rect: Rect,
    pub color: Rgb,
    /// Opacity of the dim over the rest of the output, 0..1.
    pub dim: f64,
    /// `None`: the size is fixed. `Some(min)`: corners resize, down to `min`.
    pub resize: Option<(f64, f64)>,
    /// Resize in whole steps of this size (e.g. a terminal's cell).
    pub step: Option<(f64, f64)>,
    /// Other rects to snap to (and alongside, `gap` apart).
    pub snap_to: Vec<Rect>,
    /// Gap kept from the output's edges and from `snap_to` rects when snapping.
    pub gap: f64,
    /// Snap distance, logical px; 0 starts with snapping off.
    pub snap: f64,
    /// Font for the popup; default: fontconfig's monospace.
    pub font: Option<String>,
    /// The rectangle follows the pointer, centered on it, and a click drops it: for
    /// something new that has no place yet.
    pub follow: bool,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Placed(Rect),
    Cancelled,
}

const NUDGE: f64 = 1.0;
const NUDGE_FAST: f64 = 10.0;
/// How far outside a mark's ring a press still grabs its corner, logical px.
const CORNER_SLOP: f64 = 8.0;
/// Space between the marks and the popup, logical px.
const POPUP_GAP: f64 = 4.0;
const TEXT: Rgb = (0xee, 0xee, 0xee);
const DIM_TEXT: Rgb = (0x90, 0x90, 0x90);
/// Thickness of an alignment line, logical px.
const LINE: i32 = 1;
/// Width of the key column in the popup, in characters.
const KEY_COLS: usize = 13;

fn missing<E: std::fmt::Display>(what: &'static str) -> impl FnOnce(E) -> String {
    move |e| format!("compositor lacks {what}: {e}")
}

pub fn run(opts: Options) -> Result<Outcome, String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();

    let compositor = CompositorState::bind(&globals, &qh).map_err(missing("wl_compositor"))?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(missing("wlr-layer-shell"))?;
    let shm = Shm::bind(&globals, &qh).map_err(missing("wl_shm"))?;
    let subcompositor = SubcompositorState::bind(compositor.wl_compositor().clone(), &globals, &qh)
        .map_err(missing("wl_subcompositor"))?;
    let viewporter: WpViewporter = globals
        .bind(&qh, 1..=1, Noop)
        .map_err(missing("wp_viewporter"))?;
    let fractional: Option<WpFractionalScaleManagerV1> = globals.bind(&qh, 1..=1, Noop).ok();

    // Without a font draga still works, just without the popup.
    let text = match Text::load(opts.font.as_deref()) {
        Ok(t) => Some(t),
        Err(e) => {
            eprintln!("draga: no popup: {e}");
            None
        }
    };
    let pool = SlotPool::new(64 * 1024, &shm).map_err(|e| e.to_string())?;
    let mut app = App {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        shm,
        compositor,
        pool,
        surfaces: None,
        keyboard: None,
        pointer: None,
        cursor: None,
        size: None,
        scale: 1.0,
        fractional: false,
        rect: opts.rect,
        guides: Guides::default(),
        lines: Vec::new(),
        grab: None,
        mods: Modifiers::default(),
        snap: opts.snap > 0.0,
        text,
        show_help: true,
        popup_size: (0.0, 0.0),
        opts,
        outcome: None,
    };
    // Second roundtrip collects the output names.
    for _ in 0..2 {
        queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    }

    let output = match &app.opts.output {
        None => None,
        Some(name) => {
            let outputs = app.output_state.outputs().collect::<Vec<_>>();
            let named = |o: &wl_output::WlOutput| app.output_state.info(o).and_then(|i| i.name);
            match outputs.iter().find(|o| named(o).as_deref() == Some(name)) {
                Some(o) => Some(o.clone()),
                None => {
                    let names = outputs
                        .iter()
                        .filter_map(named)
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Err(format!("no output named {name:?} (outputs: {names})"));
                }
            }
        }
    };
    if let Some(info) = output.as_ref().and_then(|o| app.output_state.info(o)) {
        app.scale = info.scale_factor as f64;
    }

    let surface = app.compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(
        &qh,
        surface,
        Layer::Overlay,
        Some("draga"),
        output.as_ref(),
    );
    layer.set_anchor(Anchor::all());
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    let viewport = viewporter.get_viewport(layer.wl_surface(), &qh, Noop);
    if let Some(f) = &fractional {
        f.get_fractional_scale(layer.wl_surface(), &qh, ScaleData);
    }

    let no_input = Region::new(&app.compositor).map_err(|e| e.to_string())?;
    let child = || {
        let (subsurface, surface) =
            subcompositor.create_subsurface(layer.wl_surface().clone(), &qh);
        surface.set_input_region(Some(no_input.wl_region()));
        let viewport = viewporter.get_viewport(&surface, &qh, Noop);
        Child {
            subsurface,
            surface,
            viewport,
        }
    };
    // Stacked in this order: the marks and popup stay over the lines.
    let lines = std::array::from_fn(|_| child());
    let (marks, popup) = (child(), child());
    layer.commit();

    app.surfaces = Some(Surfaces {
        layer,
        viewport,
        lines,
        marks,
        popup,
    });
    while app.outcome.is_none() {
        queue
            .blocking_dispatch(&mut app)
            .map_err(|e| e.to_string())?;
    }
    Ok(app.outcome.take().expect("loop exits on an outcome"))
}

struct Child {
    subsurface: wl_subsurface::WlSubsurface,
    surface: wl_surface::WlSurface,
    viewport: WpViewport,
}

struct Surfaces {
    layer: LayerSurface,
    viewport: WpViewport,
    /// The alignment lines, one surface each, unmapped while unused.
    lines: [Child; geom::MAX_LINES],
    marks: Child,
    popup: Child,
}

#[derive(Clone, Copy)]
enum GrabKind {
    Move,
    Resize(Corner),
}

struct Grab {
    pointer: (f64, f64),
    origin: Rect,
    kind: GrabKind,
}

struct App {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    compositor: CompositorState,
    pool: SlotPool,
    surfaces: Option<Surfaces>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<ThemedPointer>,
    cursor: Option<CursorIcon>,
    /// Output size in logical px, once configured.
    size: Option<(f64, f64)>,
    scale: f64,
    /// Set once wp_fractional_scale reports; integer scale events are ignored after that.
    fractional: bool,
    rect: Rect,
    guides: Guides,
    /// The alignment lines on screen.
    lines: Vec<geom::Line>,
    grab: Option<Grab>,
    mods: Modifiers,
    snap: bool,
    text: Option<Text>,
    show_help: bool,
    /// Logical size of the popup as last drawn.
    popup_size: (f64, f64),
    opts: Options,
    outcome: Option<Outcome>,
}

impl App {
    fn surfaces(&self) -> &Surfaces {
        self.surfaces
            .as_ref()
            .expect("surfaces exist before the first configure")
    }

    fn limits(&self, snap: bool) -> Limits {
        Limits {
            output: self.size.unwrap_or((f64::MAX, f64::MAX)),
            min: self.opts.resize.unwrap_or((1.0, 1.0)),
            snap: (snap && self.snap && !self.mods.ctrl).then_some(self.opts.snap),
            step: self.opts.step,
        }
    }

    fn draw_dim(&mut self) {
        let Some((w, h)) = self.size else { return };
        let (buffer, canvas) = self
            .pool
            .create_buffer(1, 1, 4, wl_shm::Format::Argb8888)
            .expect("1×1 shm buffer");
        canvas[..4].copy_from_slice(&[
            0,
            0,
            0,
            (self.opts.dim.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]);
        let s = self.surfaces();
        let surface = s.layer.wl_surface();
        buffer.attach_to(surface).expect("fresh buffer");
        s.viewport.set_destination(w as i32, h as i32);
        surface.damage_buffer(0, 0, 1, 1);
    }

    fn draw_marks(&mut self) {
        let (lw, lh) = marks::surface_size(self.rect.w, self.rect.h);
        let (width, height) = (
            (lw * self.scale).ceil() as u32,
            (lh * self.scale).ceil() as u32,
        );
        let (buffer, canvas) = self
            .pool
            .create_buffer(
                width as i32,
                height as i32,
                width as i32 * 4,
                wl_shm::Format::Argb8888,
            )
            .expect("marks shm buffer");
        marks::draw(
            canvas,
            width,
            height,
            self.scale,
            self.rect.w,
            self.rect.h,
            self.opts.color,
        );
        let c = &self.surfaces().marks;
        buffer.attach_to(&c.surface).expect("fresh buffer");
        c.viewport
            .set_destination(lw.round() as i32, lh.round() as i32);
        c.surface.damage_buffer(0, 0, width as i32, height as i32);
        c.surface.commit();
    }

    fn popup_lines(&self) -> Vec<Line> {
        let r = self.rect;
        let color = self.opts.color;
        let row =
            |key: &str, action: String| vec![(format!("{key:<KEY_COLS$}"), color), (action, TEXT)];
        let mut lines = vec![vec![
            (format!("{}, {}", r.x, r.y), TEXT),
            (format!("   {} × {}", r.w, r.h), DIM_TEXT),
        ]];
        if self.opts.follow {
            lines.insert(0, vec![("Click to choose a location".to_string(), color)]);
            lines.push(row("click", "place here".into()));
        } else {
            lines.push(row("drag", "move".into()));
            if self.opts.resize.is_some() {
                lines.push(row("drag corner", "resize".into()));
            }
        }
        lines.push(row("arrows", "nudge (shift ×10)".into()));
        if self.opts.resize.is_some() {
            lines.push(row("alt arrows", "size".into()));
        }
        if self.opts.snap > 0.0 {
            lines.push(row(
                "s",
                format!(
                    "snap {}  (ctrl: skip)",
                    if self.snap { "on" } else { "off" }
                ),
            ));
        }
        lines.push(row("enter / esc", "place / cancel".into()));
        lines.push(row("h", "hide help".into()));
        lines
    }

    fn draw_popup(&mut self) {
        let lines = self.popup_lines();
        let (scale, color) = (self.scale, self.opts.color);
        let Some(text) = &mut self.text else { return };
        let surface = &self
            .surfaces
            .as_ref()
            .expect("surfaces exist before the first configure")
            .popup
            .surface;
        if !self.show_help {
            surface.attach(None, 0, 0);
            surface.commit();
            return;
        }
        let (lw, lh) = text.size(&lines);
        let (width, height) = ((lw * scale).ceil() as u32, (lh * scale).ceil() as u32);
        let (buffer, canvas) = self
            .pool
            .create_buffer(
                width as i32,
                height as i32,
                width as i32 * 4,
                wl_shm::Format::Argb8888,
            )
            .expect("popup shm buffer");
        text.draw(canvas, width, height, scale, &lines, color);
        let c = &self.surfaces().popup;
        buffer.attach_to(&c.surface).expect("fresh buffer");
        c.viewport.set_destination(lw as i32, lh as i32);
        c.surface.damage_buffer(0, 0, width as i32, height as i32);
        c.surface.commit();
        self.popup_size = (lw, lh);
    }

    /// A line for each edge or center in line with another rect's, or with the output's
    /// center, while snapping is on.
    /// Only the lines that changed are touched: this runs on every pointer motion.
    fn draw_lines(&mut self) {
        let lines = if self.limits(true).snap.is_some() {
            self.guides.aligned(self.rect)
        } else {
            Vec::new()
        };
        if lines == self.lines {
            return;
        }
        let (r, g, b) = self.opts.color;
        let surfaces = &self
            .surfaces
            .as_ref()
            .expect("surfaces exist before the first configure")
            .lines;
        for (i, child) in surfaces.iter().enumerate() {
            if lines.get(i) == self.lines.get(i) {
                continue;
            }
            let Some(l) = lines.get(i) else {
                child.surface.attach(None, 0, 0);
                child.surface.commit();
                continue;
            };
            let (buffer, canvas) = self
                .pool
                .create_buffer(1, 1, 4, wl_shm::Format::Argb8888)
                .expect("1×1 shm buffer");
            canvas[..4].copy_from_slice(&[b, g, r, 0xff]);
            buffer.attach_to(&child.surface).expect("fresh buffer");
            let at = l.at.floor() as i32 - if l.far { LINE } else { 0 };
            let from = l.from.round() as i32;
            let length = (l.to.round() as i32 - from).max(1);
            let ((x, y), (w, h)) = match l.axis {
                0 => ((at, from), (LINE, length)),
                _ => ((from, at), (length, LINE)),
            };
            child.subsurface.set_position(x, y);
            child.viewport.set_destination(w, h);
            child.surface.damage_buffer(0, 0, 1, 1);
            child.surface.commit();
        }
        self.lines = lines;
    }

    /// Positions the marks and popup at the current rect and commits the overlay.
    fn place(&mut self) {
        self.draw_lines();
        let s = self.surfaces();
        let r = self.rect;
        s.marks
            .subsurface
            .set_position((r.x - MARGIN).round() as i32, (r.y - MARGIN).round() as i32);

        // Below the marks, or above them, or inside the top if neither fits.
        let (out_w, out_h) = self.size.unwrap_or((f64::MAX, f64::MAX));
        let (pw, ph) = self.popup_size;
        let below = r.bottom() + MARGIN + POPUP_GAP;
        let above = r.y - MARGIN - POPUP_GAP - ph;
        let y = if below + ph <= out_h {
            below
        } else if above >= 0.0 {
            above
        } else {
            r.y + POPUP_GAP
        };
        let x = r.x.clamp(0.0, (out_w - pw).max(0.0));
        s.popup
            .subsurface
            .set_position(x.round() as i32, y.round() as i32);
        s.layer.commit();
    }

    fn set_rect(&mut self, rect: Rect) {
        if rect == self.rect {
            return;
        }
        let resized = (rect.w, rect.h) != (self.rect.w, self.rect.h);
        self.rect = rect;
        if resized {
            self.draw_marks();
        }
        self.draw_popup();
        self.place();
    }

    fn corner_at(&self, (x, y): (f64, f64)) -> Option<Corner> {
        self.opts.resize?;
        self.rect
            .corners()
            .into_iter()
            .find(|(_, cx, cy)| (x - cx).hypot(y - cy) <= RING_RADIUS + CORNER_SLOP)
            .map(|(c, _, _)| c)
    }

    fn set_cursor(&mut self, conn: &Connection, icon: CursorIcon) {
        if self.cursor == Some(icon) {
            return;
        }
        if let Some(p) = &self.pointer {
            let _ = p.set_cursor(conn, icon);
            self.cursor = Some(icon);
        }
    }

    fn hover_cursor(&self, pos: (f64, f64)) -> CursorIcon {
        match self.corner_at(pos) {
            Some(Corner::TopLeft | Corner::BottomRight) => CursorIcon::NwseResize,
            Some(Corner::TopRight | Corner::BottomLeft) => CursorIcon::NeswResize,
            None => CursorIcon::Move,
        }
    }

    fn key(&mut self, event: &KeyEvent) {
        let step = if self.mods.shift { NUDGE_FAST } else { NUDGE };
        let (dx, dy) = match event.keysym {
            Keysym::Left => (-step, 0.0),
            Keysym::Right => (step, 0.0),
            Keysym::Up => (0.0, -step),
            Keysym::Down => (0.0, step),
            Keysym::Escape => return self.outcome = Some(Outcome::Cancelled),
            Keysym::Return | Keysym::KP_Enter => {
                return self.outcome = Some(Outcome::Placed(self.rect));
            }
            Keysym::s | Keysym::S if self.opts.snap > 0.0 => {
                self.snap = !self.snap;
                self.draw_popup();
                return self.place();
            }
            Keysym::h | Keysym::H | Keysym::question => {
                self.show_help = !self.show_help;
                self.draw_popup();
                return self.place();
            }
            _ => return,
        };
        let lim = self.limits(false);
        let rect = if self.mods.alt && self.opts.resize.is_some() {
            // With steps, each press is one step.
            let (dx, dy) = match self.opts.step {
                Some((sw, sh)) => (dx.signum() * sw, dy.signum() * sh),
                None => (dx, dy),
            };
            geom::resized(self.rect, Corner::BottomRight, dx, dy, &self.guides, &lim)
        } else {
            geom::moved(self.rect, dx, dy, &self.guides, &lim)
        };
        self.set_rect(rect);
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.outcome = Some(Outcome::Cancelled);
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let first = self.size.is_none();
        let size = (configure.new_size.0 as f64, configure.new_size.1 as f64);
        self.size = Some(size);
        self.guides = Guides::new(size, &self.opts.snap_to, self.opts.gap);
        self.draw_dim();
        if first {
            self.draw_marks();
            self.draw_popup();
        }
        // Keep the rect on the output, in case it started (partly) off it.
        let rect = geom::moved(self.rect, 0.0, 0.0, &self.guides, &self.limits(false));
        self.set_rect(rect);
        self.place();
    }
}

impl App {
    /// With `follow`: centers the rectangle on the pointer, snapped and kept on the output
    /// as a drag is.
    fn follow(&mut self, pointer: (f64, f64)) {
        if !self.opts.follow {
            return;
        }
        let (dx, dy) = (
            pointer.0 - (self.rect.x + self.rect.w / 2.0),
            pointer.1 - (self.rect.y + self.rect.h / 2.0),
        );
        let lim = self.limits(true);
        let rect = geom::moved(self.rect, dx, dy, &self.guides, &lim);
        self.set_rect(rect);
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if Some(&event.surface) != self.surfaces.as_ref().map(|s| s.layer.wl_surface()) {
                continue;
            }
            match event.kind {
                PointerEventKind::Enter { .. } => {
                    self.cursor = None;
                    let icon = self.hover_cursor(event.position);
                    self.set_cursor(conn, icon);
                    self.follow(event.position);
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } if self.opts.follow => {
                    self.follow(event.position);
                    self.outcome = Some(Outcome::Placed(self.rect));
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => {
                    let kind = self
                        .corner_at(event.position)
                        .map_or(GrabKind::Move, GrabKind::Resize);
                    self.grab = Some(Grab {
                        pointer: event.position,
                        origin: self.rect,
                        kind,
                    });
                    if matches!(kind, GrabKind::Move) {
                        self.set_cursor(conn, CursorIcon::Grabbing);
                    }
                }
                PointerEventKind::Press {
                    button: BTN_RIGHT, ..
                } => {
                    self.outcome = Some(Outcome::Cancelled);
                }
                PointerEventKind::Motion { .. } => match &self.grab {
                    Some(g) => {
                        let (dx, dy) = (
                            event.position.0 - g.pointer.0,
                            event.position.1 - g.pointer.1,
                        );
                        let lim = self.limits(true);
                        let rect = match g.kind {
                            GrabKind::Move => geom::moved(g.origin, dx, dy, &self.guides, &lim),
                            GrabKind::Resize(c) => {
                                geom::resized(g.origin, c, dx, dy, &self.guides, &lim)
                            }
                        };
                        self.set_rect(rect);
                    }
                    None if self.opts.follow => self.follow(event.position),
                    None => {
                        let icon = self.hover_cursor(event.position);
                        self.set_cursor(conn, icon);
                    }
                },
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } if self.grab.is_some() => {
                    self.outcome = Some(Outcome::Placed(self.rect));
                }
                _ => {}
            }
        }
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.key(&event);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.key(&event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.mods = modifiers;
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            let cursor_surface = self.compositor.create_surface(qh);
            self.pointer = self
                .seat_state
                .get_pointer_with_theme::<_, ()>(
                    qh,
                    &seat,
                    self.shm.wl_shm(),
                    cursor_surface,
                    ThemeSpec::default(),
                )
                .ok();
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard
            && let Some(k) = self.keyboard.take()
        {
            k.release();
        }
        if capability == Capability::Pointer {
            self.pointer = None;
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        factor: i32,
    ) {
        if !self.fractional {
            self.set_scale(factor as f64);
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl App {
    fn set_scale(&mut self, scale: f64) {
        if scale > 0.0 && scale != self.scale {
            self.scale = scale;
            if self.size.is_some() {
                self.draw_marks();
                self.draw_popup();
                self.place();
            }
        }
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

/// User data for protocol objects without events.
struct Noop;

macro_rules! no_events {
    ($($iface:ty),*) => {$(
        impl Dispatch2<$iface, App> for Noop {
            fn event(&self, _: &mut App, _: &$iface, _: <$iface as Proxy>::Event, _: &Connection, _: &QueueHandle<App>) {}
        }
    )*};
}
no_events!(WpViewporter, WpViewport, WpFractionalScaleManagerV1);

struct ScaleData;

impl Dispatch2<WpFractionalScaleV1, App> for ScaleData {
    fn event(
        &self,
        state: &mut App,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.fractional = true;
            state.set_scale(scale as f64 / 120.0);
        }
    }
}

delegate_registry!(App);
delegate_dispatch2!(App);
