use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::mutex::Mutex;
use egui::{CursorIcon, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{Clamped, JsCast, JsValue};
use web_sys::{
    CanvasRenderingContext2d, ClipboardEvent, EventTarget, HtmlCanvasElement, HtmlElement,
    ImageData, KeyboardEvent, MouseEvent, PointerEvent, WheelEvent, Window,
};

use crate::app::TekkSdrApp;
use crate::sw_rasterizer::SoftwareRasterizer;
use crate::theme;

#[derive(Default)]
struct BrowserLocalStorage;

impl eframe::Storage for BrowserLocalStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        web_sys::window()?
            .local_storage()
            .ok()??
            .get_item(key)
            .ok()?
    }

    fn set_string(&mut self, key: &str, value: String) {
        if let Some(win) = web_sys::window() {
            if let Ok(Some(ls)) = win.local_storage() {
                let _ = ls.set_item(key, &value);
            }
        }
    }

    fn remove_string(&mut self, key: &str) {
        if let Some(win) = web_sys::window() {
            if let Ok(Some(ls)) = win.local_storage() {
                let _ = ls.remove_item(key);
            }
        }
    }

    fn flush(&mut self) {}
}

struct RegisteredListener {
    target: EventTarget,
    event_name: &'static str,
    callback: js_sys::Function,
}

struct RunnerInner {
    canvas: HtmlCanvasElement,
    ctx2d: CanvasRenderingContext2d,
    egui_ctx: egui::Context,
    app: TekkSdrApp,
    rasterizer: SoftwareRasterizer,
    pending_events: Vec<Event>,
    modifiers: Modifiers,
    focused: bool,
    active_pointers: HashMap<i32, Pos2>,
    last_pinch_dist: Option<f32>,
    last_cursor: CursorIcon,
    start_ms: f64,
    last_save_ms: f64,
    last_render_ms: f64,
}

impl RunnerInner {
    fn set_modifiers(&mut self, mods: Modifiers) {
        if self.modifiers != mods {
            self.modifiers = mods;
            self.pending_events.push(Event::ModifiersChanged(mods));
        }
    }
}

#[derive(Clone)]
pub struct Canvas2dRunner {
    destroyed: Rc<Cell<bool>>,
    next_repaint_ms: Arc<Mutex<f64>>,
    inner: Rc<RefCell<Option<RunnerInner>>>,
    listeners: Rc<RefCell<Vec<RegisteredListener>>>,
    closures: Rc<RefCell<Vec<Box<dyn core::any::Any>>>>,
}

impl Default for Canvas2dRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl Canvas2dRunner {
    pub fn new() -> Self {
        Self {
            destroyed: Rc::new(Cell::new(false)),
            next_repaint_ms: Arc::new(Mutex::new(0.0)),
            inner: Rc::new(RefCell::new(None)),
            listeners: Rc::new(RefCell::new(Vec::new())),
            closures: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn start(&self, initial_canvas: HtmlCanvasElement) -> Result<(), JsValue> {
        let window = web_sys::window().ok_or_else(|| JsValue::from_str("No browser Window"))?;
        let document = window
            .document()
            .ok_or_else(|| JsValue::from_str("No browser Document"))?;

        // Ensure we obtain a clean 2D context; if a failed WebGL probe touched this canvas element,
        // clone and replace it in place so getContext("2d") always succeeds.
        let (canvas, ctx2d) = match acquire_2d_context(&initial_canvas) {
            Some(ctx) => (initial_canvas, ctx),
            None => {
                let fresh = document
                    .create_element("canvas")?
                    .dyn_into::<HtmlCanvasElement>()?;
                fresh.set_id(&initial_canvas.id());
                fresh.set_class_name(&initial_canvas.class_name());
                if let Some(parent) = initial_canvas.parent_node() {
                    parent.replace_child(&fresh, &initial_canvas)?;
                }
                let ctx = acquire_2d_context(&fresh).ok_or_else(|| {
                    JsValue::from_str("Neither WebGL nor HTML5 Canvas 2D is available")
                })?;
                (fresh, ctx)
            }
        };

        let _ = canvas.set_attribute("tabindex", "0");
        focus_canvas_without_scroll(&canvas);

        let egui_ctx = egui::Context::default();
        egui_ctx.add_glyph_rasterizer(crate::canvas_glyphs::browser_glyph_rasterizer());
        egui_ctx.options_mut(|o| {
            o.zoom_with_keyboard = false;
            o.zoom_factor = 1.0;
        });

        let repaint_deadline = Arc::clone(&self.next_repaint_ms);
        egui_ctx.set_request_repaint_callback(move |info| {
            let delay_ms = info.delay.as_secs_f64() * 1000.0;
            let target = now_ms() + delay_ms;
            let mut lock = repaint_deadline.lock();
            if target < *lock {
                *lock = target;
            }
        });

        let storage = BrowserLocalStorage;
        let app = TekkSdrApp::new_with_storage(&egui_ctx, Some(&storage));

        let now = now_ms();
        *self.inner.borrow_mut() = Some(RunnerInner {
            canvas: canvas.clone(),
            ctx2d,
            egui_ctx,
            app,
            rasterizer: SoftwareRasterizer::new(),
            pending_events: Vec::with_capacity(32),
            modifiers: Modifiers::default(),
            focused: true,
            active_pointers: HashMap::new(),
            last_pinch_dist: None,
            last_cursor: CursorIcon::Default,
            start_ms: now,
            last_save_ms: now,
            last_render_ms: 0.0,
        });

        self.destroyed.set(false);
        *self.next_repaint_ms.lock() = 0.0;

        self.install_event_listeners(&window, &canvas)?;

        // Render initial frame synchronously so the UI appears immediately behind the fading overlay
        self.step_and_paint(true);
        self.schedule_raf(&window);

        Ok(())
    }

    pub fn destroy(&self) {
        self.destroyed.set(true);
        if let Ok(mut list) = self.listeners.try_borrow_mut() {
            for item in list.drain(..) {
                let _ = item
                    .target
                    .remove_event_listener_with_callback(item.event_name, &item.callback);
            }
        }
        if let Ok(mut guard) = self.inner.try_borrow_mut() {
            if let Some(mut st) = guard.take() {
                let mut storage = BrowserLocalStorage;
                st.app.save_to_storage(&mut storage);
            }
        }
        if let Ok(mut closures) = self.closures.try_borrow_mut() {
            closures.clear();
        }
    }

    fn request_immediate_repaint(&self) {
        *self.next_repaint_ms.lock() = 0.0;
    }

    fn schedule_raf(&self, window: &Window) {
        let runner = self.clone();
        let win_clone = window.clone();
        let cb: Rc<RefCell<Option<Closure<dyn FnMut()>>>> = Rc::new(RefCell::new(None));
        let cb_for_loop = cb.clone();

        *cb.borrow_mut() = Some(Closure::wrap(Box::new(move || {
            if runner.destroyed.get() {
                let _ = cb_for_loop.borrow_mut().take();
                return;
            }

            let now = now_ms();
            let due = now >= *runner.next_repaint_ms.lock();
            let active_work = runner
                .inner
                .try_borrow()
                .ok()
                .and_then(|g| {
                    g.as_ref().map(|s| {
                        !s.pending_events.is_empty()
                            || s.app.is_active_or_pending()
                            || (now - s.last_render_ms) >= 500.0
                    })
                })
                .unwrap_or(false);

            if due || active_work {
                *runner.next_repaint_ms.lock() = f64::INFINITY;
                runner.step_and_paint(true);
            }

            let borrow = cb_for_loop.borrow();
            if let Some(closure) = borrow.as_ref() {
                let _ = win_clone.request_animation_frame(closure.as_ref().unchecked_ref());
            }
        }) as Box<dyn FnMut()>));

        let borrow = cb.borrow();
        if let Some(closure) = borrow.as_ref() {
            let _ = window.request_animation_frame(closure.as_ref().unchecked_ref());
        }
    }

    fn step_and_paint(&self, do_paint: bool) {
        let Ok(mut guard) = self.inner.try_borrow_mut() else {
            return;
        };
        let Some(st) = guard.as_mut() else {
            return;
        };

        let Some(window) = web_sys::window() else {
            return;
        };

        let css_w = window
            .inner_width()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(1280.0)
            .max(1.0) as f32;
        let css_h = window
            .inner_height()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(720.0)
            .max(1.0) as f32;
        let raw_dpr = (window.device_pixel_ratio() as f32).clamp(1.0, 2.0);
        // Cap software rasterizer pixel density sensibly on mobile & ultra-high-DPI screens
        let is_mobile_viewport = css_w.min(css_h) < 540.0;
        let max_dpr = if is_mobile_viewport {
            1.15
        } else if css_w * css_h > 1_600_000.0 {
            1.25
        } else {
            1.5
        };
        let ppp = if raw_dpr.is_finite() && raw_dpr > 0.0 {
            raw_dpr.min(max_dpr)
        } else {
            1.0
        };

        let phys_w = ((css_w * ppp).round() as u32).max(1);
        let phys_h = ((css_h * ppp).round() as u32).max(1);
        if st.canvas.width() != phys_w {
            st.canvas.set_width(phys_w);
        }
        if st.canvas.height() != phys_h {
            st.canvas.set_height(phys_h);
        }

        let logical_w = (phys_w as f32) / ppp;
        let logical_h = (phys_h as f32) / ppp;

        let now = now_ms();
        let mut raw_input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(logical_w, logical_h),
            )),
            time: Some((now - st.start_ms) / 1000.0),
            focused: st.focused,
            events: core::mem::take(&mut st.pending_events),
            max_texture_side: Some(SoftwareRasterizer::MAX_TEXTURE_SIDE),
            ..Default::default()
        };
        raw_input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);

        st.egui_ctx.set_pixels_per_point(ppp);

        let mut full_output = st.egui_ctx.run_ui(raw_input, |ui| {
            st.app.step_logic(ui.ctx());
            st.app.show_ui(ui);
        });

        // Handle cursor & clipboard/link output commands
        if full_output.platform_output.cursor_icon != st.last_cursor {
            st.last_cursor = full_output.platform_output.cursor_icon;
            if let Some(el) = st.canvas.dyn_ref::<HtmlElement>() {
                let _ = el
                    .style()
                    .set_property("cursor", cursor_css_name(st.last_cursor));
            }
        }
        for cmd in full_output.platform_output.commands {
            match cmd {
                egui::OutputCommand::CopyText(text) => {
                    if window.is_secure_context() {
                        let _ = window.navigator().clipboard().write_text(&text);
                    }
                }
                egui::OutputCommand::OpenUrl(open_url) => {
                    let target = if open_url.new_tab { "_blank" } else { "_self" };
                    let _ = window.open_with_url_and_target(&open_url.url, target);
                }
                _ => {}
            }
        }

        st.rasterizer
            .apply_textures_delta(&mut full_output.textures_delta);

        if do_paint {
            let primitives = st
                .egui_ctx
                .tessellate(full_output.shapes, full_output.pixels_per_point);
            let fb = st.rasterizer.render_frame(
                phys_w as usize,
                phys_h as usize,
                theme::BG_CANVAS,
                &primitives,
                full_output.pixels_per_point,
            );
            if let Ok(img) =
                ImageData::new_with_u8_clamped_array_and_sh(Clamped(fb), phys_w, phys_h)
            {
                let _ = st.ctx2d.put_image_data(&img, 0.0, 0.0);
            }
            st.last_render_ms = now;
        }

        // Periodic auto-save every 30s
        if now - st.last_save_ms >= 30_000.0 {
            let mut storage = BrowserLocalStorage;
            st.app.save_to_storage(&mut storage);
            st.last_save_ms = now;
        }
    }

    fn add_listener<E, F>(
        &self,
        target: &EventTarget,
        event_name: &'static str,
        mut handler: F,
    ) -> Result<(), JsValue>
    where
        E: JsCast + 'static,
        F: FnMut(E) + 'static,
    {
        let closure = Closure::wrap(Box::new(move |ev: web_sys::Event| {
            if let Ok(typed) = ev.dyn_into::<E>() {
                handler(typed);
            }
        }) as Box<dyn FnMut(web_sys::Event)>);

        let callback: js_sys::Function = closure
            .as_ref()
            .unchecked_ref::<js_sys::Function>()
            .clone();
        target.add_event_listener_with_callback(event_name, &callback)?;

        self.listeners.borrow_mut().push(RegisteredListener {
            target: target.clone(),
            event_name,
            callback,
        });
        self.closures.borrow_mut().push(Box::new(closure));
        Ok(())
    }

    fn install_event_listeners(
        &self,
        window: &Window,
        canvas: &HtmlCanvasElement,
    ) -> Result<(), JsValue> {
        let win_target: &EventTarget = window.as_ref();
        let canvas_target: &EventTarget = canvas.as_ref();

        // Prevent context menu on right-click (used for VFO digit decrement & panning)
        self.add_listener(canvas_target, "contextmenu", |ev: MouseEvent| {
            ev.prevent_default();
        })?;

        // Resize
        {
            let r = self.clone();
            self.add_listener(win_target, "resize", move |_: web_sys::Event| {
                r.request_immediate_repaint();
            })?;
        }

        // Pointer move (supports single-pointer cursor/touch drag AND two-finger pinch-to-zoom!)
        {
            let r = self.clone();
            self.add_listener(win_target, "pointermove", move |ev: PointerEvent| {
                if let Ok(mut guard) = r.inner.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        let mods = modifiers_from_mouse(&ev);
                        st.set_modifiers(mods);
                        let pos = pointer_pos(&st.canvas, ev.client_x(), ev.client_y());
                        let pid = ev.pointer_id();
                        if st.active_pointers.contains_key(&pid) {
                            st.active_pointers.insert(pid, pos);
                        }
                        if st.active_pointers.len() == 2 {
                            let mut it = st.active_pointers.values();
                            if let (Some(&p0), Some(&p1)) = (it.next(), it.next()) {
                                let dist = p0.distance(p1).max(8.0);
                                if let Some(prev) = st.last_pinch_dist {
                                    let factor = (dist / prev).clamp(0.8, 1.25);
                                    if (factor - 1.0).abs() > 0.004 {
                                        let mid = Pos2::new((p0.x + p1.x) * 0.5, (p0.y + p1.y) * 0.5);
                                        st.pending_events.push(Event::PointerMoved(mid));
                                        st.pending_events.push(Event::Zoom(factor));
                                    }
                                }
                                st.last_pinch_dist = Some(dist);
                            }
                        } else {
                            st.last_pinch_dist = None;
                            st.pending_events.push(Event::PointerMoved(pos));
                        }
                    }
                }
                r.request_immediate_repaint();
            })?;
        }

        // Pointer down (unified mouse + touch; runs synchronous logic+UI step so WebUSB/WebAudio/Fullscreen keep user gesture!)
        {
            let r = self.clone();
            self.add_listener(canvas_target, "pointerdown", move |ev: PointerEvent| {
                if ev.pointer_type() == "touch" {
                    ev.prevent_default();
                }
                let mut pushed = false;
                if let Ok(mut guard) = r.inner.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        focus_canvas_without_scroll(&st.canvas);
                        st.focused = true;
                        let mods = modifiers_from_mouse(&ev);
                        st.set_modifiers(mods);
                        let pos = pointer_pos(&st.canvas, ev.client_x(), ev.client_y());
                        st.active_pointers.insert(ev.pointer_id(), pos);
                        if st.active_pointers.len() == 2 {
                            let mut it = st.active_pointers.values();
                            if let (Some(&p0), Some(&p1)) = (it.next(), it.next()) {
                                st.last_pinch_dist = Some(p0.distance(p1).max(8.0));
                            }
                        } else if let Some(button) = mouse_button(ev.button()) {
                            st.last_pinch_dist = None;
                            st.pending_events.push(Event::PointerMoved(pos));
                            st.pending_events.push(Event::PointerButton {
                                pos,
                                button,
                                pressed: true,
                                modifiers: mods,
                            });
                            pushed = true;
                        }
                    }
                }
                if pushed {
                    r.step_and_paint(false);
                    r.request_immediate_repaint();
                }
            })?;
        }

        // Pointer up & cancel
        for ev_name in ["pointerup", "pointercancel"] {
            let r = self.clone();
            self.add_listener(win_target, ev_name, move |ev: PointerEvent| {
                let mut pushed = false;
                let is_touch = ev.pointer_type() == "touch";
                if let Ok(mut guard) = r.inner.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        st.active_pointers.remove(&ev.pointer_id());
                        if st.active_pointers.len() < 2 {
                            st.last_pinch_dist = None;
                        }
                        let mods = modifiers_from_mouse(&ev);
                        st.set_modifiers(mods);
                        if let Some(button) = mouse_button(ev.button()) {
                            let pos = pointer_pos(&st.canvas, ev.client_x(), ev.client_y());
                            st.pending_events.push(Event::PointerButton {
                                pos,
                                button,
                                pressed: false,
                                modifiers: mods,
                            });
                            if is_touch && st.active_pointers.is_empty() {
                                st.pending_events.push(Event::PointerGone);
                            }
                            pushed = true;
                        }
                    }
                }
                if pushed {
                    r.step_and_paint(false);
                    r.request_immediate_repaint();
                }
            })?;
        }

        // Pointer leave
        {
            let r = self.clone();
            self.add_listener(canvas_target, "mouseleave", move |_: MouseEvent| {
                if let Ok(mut guard) = r.inner.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        st.pending_events.push(Event::PointerGone);
                    }
                }
                r.request_immediate_repaint();
            })?;
        }

        // Mouse wheel (VFO digit scroll tuning, spectrum zoom, sidebar scroll)
        {
            let r = self.clone();
            self.add_listener(canvas_target, "wheel", move |ev: WheelEvent| {
                let unit = match ev.delta_mode() {
                    WheelEvent::DOM_DELTA_PIXEL => egui::MouseWheelUnit::Point,
                    WheelEvent::DOM_DELTA_LINE => egui::MouseWheelUnit::Line,
                    WheelEvent::DOM_DELTA_PAGE => egui::MouseWheelUnit::Page,
                    _ => egui::MouseWheelUnit::Point,
                };
                let delta = -egui::vec2(ev.delta_x() as f32, ev.delta_y() as f32);
                let modifiers = Modifiers {
                    alt: ev.alt_key(),
                    ctrl: ev.ctrl_key(),
                    shift: ev.shift_key(),
                    mac_cmd: ev.meta_key(),
                    command: ev.ctrl_key() || ev.meta_key(),
                };
                if let Ok(mut guard) = r.inner.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        if modifiers.ctrl && !st.modifiers.ctrl {
                            let zoom_factor = (0.01 * delta.y).exp();
                            st.pending_events.push(Event::Zoom(zoom_factor));
                        } else {
                            st.pending_events.push(Event::MouseWheel {
                                unit,
                                delta,
                                modifiers,
                                phase: egui::TouchPhase::Move,
                                source: egui::MouseWheelSource::Unknown,
                            });
                        }
                    }
                }
                ev.prevent_default();
                r.request_immediate_repaint();
            })?;
        }

        // Keyboard down & text input
        {
            let r = self.clone();
            self.add_listener(win_target, "keydown", move |ev: KeyboardEvent| {
                let modifiers = modifiers_from_kb(&ev);
                let key_str = ev.key();
                let logical_key = Key::from_name(&key_str);
                let physical_key = Key::from_name(&ev.code());

                let mut prevent = false;
                if let Ok(mut guard) = r.inner.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        st.set_modifiers(modifiers);
                        if !modifiers.ctrl && !modifiers.command {
                            if let Some(txt) = printable_text_from_key(&key_str) {
                                st.pending_events.push(Event::Text(txt));
                            }
                        }
                        if let Some(active_key) = logical_key.or(physical_key) {
                            st.pending_events.push(Event::Key {
                                key: active_key,
                                physical_key,
                                pressed: true,
                                repeat: ev.repeat(),
                                modifiers,
                            });
                            if matches!(
                                active_key,
                                Key::Tab
                                    | Key::Backspace
                                    | Key::ArrowLeft
                                    | Key::ArrowRight
                                    | Key::ArrowUp
                                    | Key::ArrowDown
                                    | Key::Space
                            ) {
                                prevent = true;
                            }
                        }
                    }
                }
                if prevent {
                    ev.prevent_default();
                }
                r.request_immediate_repaint();
            })?;
        }

        // Keyboard up
        {
            let r = self.clone();
            self.add_listener(win_target, "keyup", move |ev: KeyboardEvent| {
                let modifiers = modifiers_from_kb(&ev);
                let logical_key = Key::from_name(&ev.key());
                let physical_key = Key::from_name(&ev.code());
                if let Ok(mut guard) = r.inner.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        st.set_modifiers(modifiers);
                        if let Some(active_key) = logical_key.or(physical_key) {
                            st.pending_events.push(Event::Key {
                                key: active_key,
                                physical_key,
                                pressed: false,
                                repeat: false,
                                modifiers,
                            });
                        }
                    }
                }
                r.request_immediate_repaint();
            })?;
        }

        // Paste / Copy / Cut
        {
            let r = self.clone();
            self.add_listener(win_target, "paste", move |ev: ClipboardEvent| {
                if let Some(dt) = ev.clipboard_data() {
                    if let Ok(text) = dt.get_data("text") {
                        let clean = text.replace("\r\n", "\n");
                        if !clean.is_empty() {
                            if let Ok(mut guard) = r.inner.try_borrow_mut() {
                                if let Some(st) = guard.as_mut() {
                                    st.pending_events.push(Event::Paste(clean));
                                }
                            }
                            ev.prevent_default();
                            r.request_immediate_repaint();
                        }
                    }
                }
            })?;
        }
        {
            let r = self.clone();
            self.add_listener(win_target, "copy", move |_: ClipboardEvent| {
                if let Ok(mut guard) = r.inner.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        st.pending_events.push(Event::Copy);
                    }
                }
                r.step_and_paint(false);
                r.request_immediate_repaint();
            })?;
        }
        {
            let r = self.clone();
            self.add_listener(win_target, "cut", move |_: ClipboardEvent| {
                if let Ok(mut guard) = r.inner.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        st.pending_events.push(Event::Cut);
                    }
                }
                r.step_and_paint(false);
                r.request_immediate_repaint();
            })?;
        }

        // Save state on tab close / reload
        {
            let r = self.clone();
            self.add_listener(win_target, "beforeunload", move |_: web_sys::Event| {
                if let Ok(mut guard) = r.inner.try_borrow_mut() {
                    if let Some(st) = guard.as_mut() {
                        let mut storage = BrowserLocalStorage;
                        st.app.save_to_storage(&mut storage);
                    }
                }
            })?;
        }

        Ok(())
    }
}

fn acquire_2d_context(canvas: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    let opts = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&opts, &JsValue::from_str("alpha"), &JsValue::FALSE);
    let _ = js_sys::Reflect::set(
        &opts,
        &JsValue::from_str("desynchronized"),
        &JsValue::TRUE,
    );
    canvas
        .get_context_with_context_options("2d", &opts)
        .ok()
        .flatten()
        .or_else(|| canvas.get_context("2d").ok().flatten())
        .and_then(|obj| obj.dyn_into::<CanvasRenderingContext2d>().ok())
}

fn focus_canvas_without_scroll(canvas: &HtmlCanvasElement) {
    if let Some(el) = canvas.dyn_ref::<HtmlElement>() {
        let opts = web_sys::FocusOptions::new();
        opts.set_prevent_scroll(true);
        let _ = el.focus_with_options(&opts);
    }
}

fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.now())
        .unwrap_or(0.0)
}

fn pointer_pos(canvas: &HtmlCanvasElement, client_x: i32, client_y: i32) -> Pos2 {
    let rect = canvas.get_bounding_client_rect();
    Pos2::new(
        (client_x as f32) - (rect.left() as f32),
        (client_y as f32) - (rect.top() as f32),
    )
}

fn mouse_button(btn: i16) -> Option<PointerButton> {
    match btn {
        0 => Some(PointerButton::Primary),
        1 => Some(PointerButton::Middle),
        2 => Some(PointerButton::Secondary),
        3 => Some(PointerButton::Extra1),
        4 => Some(PointerButton::Extra2),
        _ => None,
    }
}

fn modifiers_from_mouse(ev: &MouseEvent) -> Modifiers {
    Modifiers {
        alt: ev.alt_key(),
        ctrl: ev.ctrl_key(),
        shift: ev.shift_key(),
        mac_cmd: ev.meta_key(),
        command: ev.ctrl_key() || ev.meta_key(),
    }
}

fn modifiers_from_kb(ev: &KeyboardEvent) -> Modifiers {
    Modifiers {
        alt: ev.alt_key(),
        ctrl: ev.ctrl_key(),
        shift: ev.shift_key(),
        mac_cmd: ev.meta_key(),
        command: ev.ctrl_key() || ev.meta_key(),
    }
}

fn printable_text_from_key(key: &str) -> Option<String> {
    if key.starts_with('F') && key.len() > 1 {
        return None;
    }
    let is_control = matches!(
        key,
        "Alt"
            | "ArrowDown"
            | "ArrowLeft"
            | "ArrowRight"
            | "ArrowUp"
            | "Backspace"
            | "CapsLock"
            | "Clear"
            | "ContextMenu"
            | "Control"
            | "Delete"
            | "End"
            | "Enter"
            | "Esc"
            | "Escape"
            | "Fn"
            | "Help"
            | "Home"
            | "Insert"
            | "Meta"
            | "NumLock"
            | "PageDown"
            | "PageUp"
            | "Pause"
            | "PrintScreen"
            | "ScrollLock"
            | "Shift"
            | "Tab"
    );
    if is_control || key.chars().count() != 1 {
        return None;
    }
    Some(key.to_string())
}

fn cursor_css_name(cursor: CursorIcon) -> &'static str {
    match cursor {
        CursorIcon::Default => "default",
        CursorIcon::None => "none",
        CursorIcon::ContextMenu => "context-menu",
        CursorIcon::Help => "help",
        CursorIcon::PointingHand => "pointer",
        CursorIcon::Progress => "progress",
        CursorIcon::Wait => "wait",
        CursorIcon::Cell => "cell",
        CursorIcon::Crosshair => "crosshair",
        CursorIcon::Text => "text",
        CursorIcon::VerticalText => "vertical-text",
        CursorIcon::Alias => "alias",
        CursorIcon::Copy => "copy",
        CursorIcon::Move => "move",
        CursorIcon::NoDrop => "no-drop",
        CursorIcon::NotAllowed => "not-allowed",
        CursorIcon::Grab => "grab",
        CursorIcon::Grabbing => "grabbing",
        CursorIcon::AllScroll => "all-scroll",
        CursorIcon::ResizeHorizontal | CursorIcon::ResizeColumn | CursorIcon::ResizeEast | CursorIcon::ResizeWest => "ew-resize",
        CursorIcon::ResizeVertical | CursorIcon::ResizeRow | CursorIcon::ResizeNorth | CursorIcon::ResizeSouth => "ns-resize",
        CursorIcon::ResizeNeSw | CursorIcon::ResizeNorthEast | CursorIcon::ResizeSouthWest => "nesw-resize",
        CursorIcon::ResizeNwSe | CursorIcon::ResizeNorthWest | CursorIcon::ResizeSouthEast => "nwse-resize",
        CursorIcon::ZoomIn => "zoom-in",
        CursorIcon::ZoomOut => "zoom-out",
    }
}
