//! The settings window. Laid out by hand at a fixed size, in the app's own dark style.

use crate::{
    ipc::{self, Command, Query, State},
    log,
    settings::{Mode, Settings},
    startup,
};
use eframe::{
    CreationContext, NativeOptions,
    egui::{
        self, Align2, Color32, ColorImage, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Id,
        Key, Mesh, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
        Vec2, ViewportBuilder, ViewportCommand, pos2, vec2,
    },
    epaint::PathStroke,
};
use std::{
    f32::consts::{PI, TAU},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute},
    System::{
        Power::{PowerGetActiveScheme, PowerReadACValueIndex},
        SystemServices::{GUID_VIDEO_POWERDOWN_TIMEOUT, GUID_VIDEO_SUBGROUP},
    },
};

const SIZE: Vec2 = vec2(1040.0, 700.0);
const STEPS: [f64; 11] = [0.5, 1.0, 2.0, 3.0, 5.0, 10.0, 15.0, 20.0, 30.0, 45.0, 60.0];

const BG: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x12);
const CARD: Color32 = Color32::from_rgb(0x11, 0x14, 0x1B);
const BORDER: Color32 = Color32::from_rgb(0x1D, 0x22, 0x2D);
const SURFACE: Color32 = Color32::from_rgb(0x17, 0x1B, 0x24);
const TRACK: Color32 = Color32::from_rgb(0x24, 0x29, 0x35);
const TEXT: Color32 = Color32::from_rgb(0xEE, 0xF1, 0xF7);
const SUB: Color32 = Color32::from_rgb(0x9A, 0xA2, 0xB5);
const VIOLET: Color32 = Color32::from_rgb(0x8B, 0x5C, 0xF6);
const CYAN: Color32 = Color32::from_rgb(0x22, 0xD3, 0xEE);
const GREEN: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
const AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
const RED: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);
const GRAY: Color32 = Color32::from_rgb(0x6B, 0x72, 0x80);

pub fn run() {
    if ipc::find_ui().is_some() {
        return crate::open_ui();
    }
    let title = ipc::ui_title().to_string_lossy();
    let options = NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size(SIZE)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_decorations(false)
            .with_icon(Arc::new(icon())),
        centered: true,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(&title, options, Box::new(|cc| Ok(Box::new(App::new(cc))))) {
        log!("settings window failed: {e}");
    }
    ipc::send(Command::WindowClosed);
}

struct App {
    settings: Settings,
    save_error: Option<String>,
    startup: bool,
    startup_error: Option<String>,
    status: Option<(State, Duration, u32)>,
    asked: Instant,
    core_started: Option<Instant>,
    windows_timeout: Option<u32>,
    timeout_read: Instant,
    tiles: [TextureHandle; 5],
    logo: TextureHandle,
    styled: bool,
}

const MODES: [(Mode, &str, &str); 5] = [
    (Mode::Aurora, "Aurora", "Flowing colors"),
    (Mode::Spectrum, "Spectrum", "Every hue"),
    (Mode::Video, "Video", "Your own clip"),
    (Mode::Blackout, "Blackout", "Drifting clock"),
    (Mode::ScreenOff, "Screen off", "Monitors off"),
];

impl App {
    fn new(cc: &CreationContext<'_>) -> Self {
        fonts(&cc.egui_ctx);
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let load = |name: &str, image| cc.egui_ctx.load_texture(name, image, TextureOptions::LINEAR);
        let i = icon();
        let logo = ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
        Self {
            settings: Settings::load(),
            save_error: None,
            startup: startup::is_enabled(),
            startup_error: None,
            status: None,
            asked: Instant::now() - Duration::from_secs(1),
            core_started: Some(Instant::now()),
            windows_timeout: windows_display_timeout(),
            timeout_read: Instant::now(),
            tiles: std::array::from_fn(|n| load(MODES[n].1, tile_picture(MODES[n].0))),
            logo: load("logo", logo),
            styled: false,
        }
    }

    /// Saves over a fresh read, so what the background app wrote is kept, and says so if it fails.
    fn change(&mut self, f: impl FnOnce(&mut Settings)) {
        let (first_run_done, tray_notice_shown) = {
            let on_disk = Settings::load();
            (on_disk.first_run_done, on_disk.tray_notice_shown)
        };
        f(&mut self.settings);
        self.settings.first_run_done |= first_run_done;
        self.settings.tray_notice_shown |= tray_notice_shown;
        self.save_error = self.settings.save().err().map(|e| {
            log!("saving settings failed: {e}");
            format!("Your settings couldn't be saved: {e}")
        });
        ipc::send(Command::ReloadSettings);
    }

    fn ask_core(&mut self) {
        if self.asked.elapsed() < Duration::from_millis(200) {
            return;
        }
        self.asked = Instant::now();
        self.status = ipc::find_core().and_then(|h| {
            Some((
                State::from(ipc::query(h, Query::State)?),
                Duration::from_millis(ipc::query(h, Query::IdleMs)? as u64),
                ipc::query(h, Query::PauseSecondsLeft)?,
            ))
        });
    }
}

impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if !self.styled {
            self.styled = true;
            style_window();
        }
        self.ask_core();
        // It can be changed in Windows' settings while this window is open.
        if self.timeout_read.elapsed() > Duration::from_secs(1) {
            self.timeout_read = Instant::now();
            self.windows_timeout = windows_display_timeout();
        }
        ui.ctx().request_repaint_after(Duration::from_millis(250));

        let p = ui.painter().clone();
        glow(&p, pos2(60.0, 0.0), 420.0, VIOLET.gamma_multiply(0.20));
        glow(&p, pos2(1040.0, 700.0), 460.0, CYAN.gamma_multiply(0.14));
        self.title_bar(ui, &p);
        self.status_card(ui, &p);
        self.idle_card(ui, &p);
        self.brightness_card(ui, &p);
        self.mode_card(ui, &p);
        self.behaviour_card(ui, &p);
    }
}

impl App {
    fn title_bar(&mut self, ui: &mut Ui, p: &Painter) {
        let drag = ui.interact(Rect::from_min_size(Pos2::ZERO, vec2(940.0, 56.0)), Id::unique("drag"), Sense::drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        p.image(self.logo.id(), Rect::from_center_size(pos2(33.0, 31.0), Vec2::splat(24.0)), full(), Color32::WHITE);
        text(p, 54.0, 31.0, Align2::LEFT_CENTER, "OLED Guard", semi(15.0), TEXT);
        let chip = Rect::from_min_max(pos2(146.0, 20.0), pos2(256.0, 42.0));
        p.rect_filled(chip, 7.0, SURFACE);
        text(p, chip.center().x, 31.0, Align2::CENTER_CENTER, "Burn-in protection", body(11.5), SUB);

        let min = window_button(ui, p, 964.0, "Minimize", SURFACE);
        p.hline(959.0..=969.0, 31.0, Stroke::new(1.2, TEXT));
        if min.clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        let close = window_button(ui, p, 1008.0, "Close", Color32::from_rgb(0xC4, 0x2B, 0x1C));
        for d in [1.0, -1.0] {
            p.line_segment([pos2(1003.0, 31.0 - 5.0 * d), pos2(1013.0, 31.0 + 5.0 * d)], Stroke::new(1.2, TEXT));
        }
        if close.clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn status_card(&mut self, ui: &mut Ui, p: &Painter) {
        card(p, 22.0, 64.0, 352.0, 680.0);
        caption(p, 46.0, 96.0, "STATUS");

        let threshold = self.settings.idle_minutes * 60.0;
        let screen_off = self.settings.mode == Mode::ScreenOff;
        // (ring fill, big text, small text, title, detail, colour)
        let (fill, big, small, title, detail, color) = match self.status {
            None if self.core_started.is_some_and(|t| t.elapsed() < Duration::from_secs(4)) => {
                (0.0, "...".into(), "starting".into(), "Starting", "Connecting to the background app.".into(), GRAY)
            }
            None => (
                0.0,
                "Off".into(),
                "not running".into(),
                "Not running",
                "The background app isn't running, so nothing is protected.".into(),
                RED,
            ),
            Some((state, idle, pause)) => match state {
                State::Active => {
                    let how = if screen_off { "screens off" } else { "protecting" };
                    (1.0, "On".into(), how.into(), "Protecting your screen", "Move the mouse or press any key to return.".into(), CYAN)
                }
                State::Disabled => (
                    0.0, "Off".into(), "protection is off".into(), "Protection is off",
                    "Static content can burn in while you're away.".into(), GRAY,
                ),
                State::Paused => (
                    0.0, "Paused".into(), format!("resumes in {}", clock(pause as f64)), "Paused",
                    "Protection resumes by itself.".into(), AMBER,
                ),
                State::HoldMedia => (
                    0.0, "Hold".into(), "countdown on hold".into(), "On hold",
                    "Media is playing. The countdown starts over when it stops.".into(), AMBER,
                ),
                State::HoldFullscreen => (
                    0.0, "Hold".into(), "countdown on hold".into(), "On hold",
                    "A fullscreen app is in front. The countdown starts over when it closes.".into(), AMBER,
                ),
                State::Monitoring => {
                    let idle = idle.as_secs_f64();
                    let detail = if idle < 3.0 {
                        "You're active. The countdown runs while you're away.".into()
                    } else {
                        format!("No input for {}.", clock(idle.floor()))
                    };
                    ((idle / threshold).min(1.0) as f32, clock((threshold - idle).max(0.0).ceil()), "until protection".into(), "Monitoring", detail, GREEN)
                }
            },
        };

        let c = pos2(187.0, 278.0);
        glow(p, c, 105.0, CYAN.gamma_multiply(0.10));
        ring(p, c, 106.0, fill);
        text(p, c.x, c.y - 6.0, Align2::CENTER_CENTER, &big, semi(if big.len() > 5 { 36.0 } else { 46.0 }), TEXT);
        text(p, c.x, c.y + 32.0, Align2::CENTER_CENTER, &small, body(13.0), SUB);

        let (title, detail, color) = match self.save_error.as_ref().or(self.startup_error.as_ref()) {
            Some(e) => ("Something went wrong", e.clone(), RED),
            None => (title, detail, color),
        };
        let galley = p.layout(detail, body(12.0), SUB, 226.0);
        let top = 552.0 - 44.0 - galley.size().y.max(30.0);
        p.rect_filled(Rect::from_min_max(pos2(46.0, top), pos2(328.0, 552.0)), 12.0, SURFACE);
        p.circle_filled(pos2(66.0, top + 21.0), 8.0, color.gamma_multiply(0.2));
        p.circle_filled(pos2(66.0, top + 21.0), 4.0, color);
        text(p, 83.0, top + 21.0, Align2::LEFT_CENTER, title, semi(14.0), TEXT);
        p.galley(pos2(83.0, top + 34.0), galley, SUB);

        text(p, 48.0, 585.0, Align2::LEFT_CENTER, "Protection enabled", semi(13.5), TEXT);
        let mut on = self.settings.enabled;
        if toggle(ui, p, pos2(305.0, 585.0), "enabled", &mut on) {
            self.change(|s| s.enabled = on);
        }

        let left = Rect::from_min_max(pos2(46.0, 614.0), pos2(182.0, 656.0));
        let right = Rect::from_min_max(pos2(192.0, 614.0), pos2(328.0, 656.0));
        if self.status.is_none() {
            if button(ui, p, left, "Start now", true).clicked() {
                self.core_started = Some(Instant::now());
                crate::spawn("--tray");
            }
        } else if button(ui, p, left, "Protect now", true).clicked() {
            ipc::send(Command::ProtectNow);
        }
        let paused = matches!(self.status, Some((State::Paused, ..)));
        if button(ui, p, right, if paused { "Resume" } else { "Pause 1 h" }, false).clicked() {
            ipc::send(Command::TogglePause);
            self.asked = Instant::now() - Duration::from_secs(1);
        }
    }

    fn idle_card(&mut self, ui: &mut Ui, p: &Painter) {
        card(p, 370.0, 64.0, 684.0, 196.0);
        caption(p, 391.0, 92.0, "ACTIVATE AFTER");
        let m = self.settings.idle_minutes;
        // Windows has its own display timeout. Always shown, and highlighted when it doesn't leave OLED Guard first.
        let (hint, color) = match self.windows_timeout {
            Some(t) => {
                let color = if t as f64 <= m * 60.0 { AMBER } else { SUB };
                (format!("Windows' own timeout: {}", minutes(t as f64 / 60.0)), color)
            }
            None => ("Windows' own timeout: never".into(), SUB),
        };
        text(p, 391.0, 112.0, Align2::LEFT_CENTER, &hint, body(12.0), color);
        text(p, 663.0, 99.0, Align2::RIGHT_CENTER, &minutes(m), semi(20.0), TEXT);
        let now = STEPS.iter().position(|s| *s >= m - 0.001).unwrap_or(STEPS.len() - 1);
        if let Some(n) = slider(ui, p, 391.0, 663.0, 145.0, "idle", now, STEPS.len() - 1) {
            self.change(|s| s.idle_minutes = STEPS[n]);
        }
        text(p, 391.0, 169.0, Align2::LEFT_CENTER, "30 sec", body(11.0), SUB);
        text(p, 663.0, 169.0, Align2::RIGHT_CENTER, "60 min", body(11.0), SUB);
    }

    fn brightness_card(&mut self, ui: &mut Ui, p: &Painter) {
        card(p, 700.0, 64.0, 1014.0, 196.0);
        caption(p, 721.0, 92.0, "BRIGHTNESS");
        let unused = self.settings.mode == Mode::ScreenOff;
        let hint = if unused { "Not used while the screens are off" } else { "Lower means less panel wear" };
        text(p, 721.0, 112.0, Align2::LEFT_CENTER, hint, body(12.0), SUB);
        let percent = (self.settings.brightness * 20.0).round() as usize * 5;
        text(p, 993.0, 99.0, Align2::RIGHT_CENTER, &format!("{percent}%"), semi(20.0), if unused { SUB } else { TEXT });
        if let Some(n) = slider(ui, p, 721.0, 993.0, 145.0, "brightness", (percent.max(15) - 15) / 5, 17) {
            self.change(|s| s.brightness = (15 + n * 5) as f64 / 100.0);
        }
        text(p, 721.0, 169.0, Align2::LEFT_CENTER, "15%", body(11.0), SUB);
        text(p, 993.0, 169.0, Align2::RIGHT_CENTER, "100%", body(11.0), SUB);
    }

    fn mode_card(&mut self, ui: &mut Ui, p: &Painter) {
        card(p, 370.0, 213.0, 1014.0, 415.0);
        caption(p, 391.0, 240.0, "PROTECTION MODE");
        if self.settings.mode == Mode::Video {
            let path = self.settings.video_path.clone().unwrap_or_default();
            let (label, color) = if Path::new(&path).is_file() {
                (Path::new(&path).file_name().unwrap_or_default().to_string_lossy().into_owned(), TEXT)
            } else {
                ("No video chosen, Aurora plays instead".into(), AMBER)
            };
            let label: String = if label.chars().count() > 40 { label.chars().take(38).chain("...".chars()).collect() } else { label };
            text(p, 878.0, 240.0, Align2::RIGHT_CENTER, &label, body(12.0), color);
            if button(ui, p, Rect::from_min_max(pos2(890.0, 226.0), pos2(993.0, 254.0)), "Choose video", false).clicked() {
                let picked = rfd::FileDialog::new()
                    .set_title("Choose a video to loop")
                    .add_filter("Videos", &["mp4", "mkv", "mov", "wmv", "avi", "webm", "m4v"])
                    .pick_file();
                if let Some(f) = picked {
                    self.change(|s| s.video_path = Some(f.to_string_lossy().into_owned()));
                }
            }
        } else {
            text(p, 993.0, 240.0, Align2::RIGHT_CENTER, "What happens on screen while you're away", body(12.0), SUB);
        }

        for (i, (mode, name, about)) in MODES.into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(391.0 + i as f32 * 122.5, 262.0), vec2(112.0, 130.0));
            let response = ui.interact(r, Id::unique(("mode", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let selected = self.settings.mode == mode;
            if selected {
                gradient(p, r, 14.0, VIOLET, CYAN);
                p.rect_filled(r.shrink(2.0), 12.0, SURFACE);
            } else {
                p.rect(r, 14.0, if response.hovered() { SURFACE } else { CARD }, Stroke::new(1.5, BORDER), StrokeKind::Inside);
            }
            let picture = Rect::from_min_size(r.min + vec2(8.0, 9.0), vec2(96.0, 64.0));
            p.image(self.tiles[i].id(), picture, full(), Color32::WHITE);
            text(p, r.left() + 11.0, r.top() + 92.0, Align2::LEFT_CENTER, name, semi(13.0), TEXT);
            text(p, r.left() + 11.0, r.top() + 111.0, Align2::LEFT_CENTER, about, body(11.5), SUB);
            focus_ring(p, &response, r, 14.0);
            if response.clicked() && !selected {
                self.change(|s| s.mode = mode);
            }
        }
    }

    fn behaviour_card(&mut self, ui: &mut Ui, p: &Painter) {
        card(p, 370.0, 432.0, 1014.0, 680.0);
        caption(p, 393.0, 459.0, "BEHAVIOUR");
        p.hline(393.0..=991.0, 564.0, Stroke::new(1.0, BORDER));
        let row = |x: f32, y: f32, id: &str, title: &str, about: &str, mut on: bool| -> Option<bool> {
            text(p, x, y - 10.0, Align2::LEFT_CENTER, title, semi(13.5), TEXT);
            text(p, x, y + 10.0, Align2::LEFT_CENTER, about, body(12.0), SUB);
            toggle(ui, p, pos2(x + 259.0, y), id, &mut on).then_some(on)
        };
        let s = self.settings.clone();
        let monitors = row(393.0, 513.0, "monitors", "Cover all monitors", "Off: only the main screen goes dark", s.all_monitors);
        let full = row(710.0, 513.0, "fullscreen", "Hold during fullscreen", "While a game or movie is in front", s.skip_when_fullscreen);
        let media = row(393.0, 616.0, "media", "Hold while media plays", "Video or music in any app", s.pause_while_media_plays);
        let start = row(710.0, 616.0, "startup", "Start with Windows", "Starts quietly in the tray", self.startup);
        if let Some(v) = monitors {
            self.change(|s| s.all_monitors = v);
        }
        if let Some(v) = full {
            self.change(|s| s.skip_when_fullscreen = v);
        }
        if let Some(v) = media {
            self.change(|s| s.pause_while_media_plays = v);
        }
        if let Some(v) = start {
            self.startup_error = startup::set(v).err().map(|e| {
                log!("start with Windows: {e}");
                format!("Start with Windows couldn't be changed: {e}")
            });
            self.startup = startup::is_enabled();
        }
    }
}

// ------------------------------------------------------------------ controls

fn button(ui: &Ui, p: &Painter, r: Rect, label: &str, accent: bool) -> Response {
    let response = ui.interact(r, Id::unique(("button", label)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let r2 = if response.is_pointer_button_down_on() { r.shrink(1.5) } else { r };
    let radius = (r.height() * 0.28).min(12.0);
    if accent {
        let k = if response.hovered() { 0.85 } else { 1.0 };
        gradient(p, r2, radius, Color32::from_rgb(0x7C, 0x4D, 0xEE).gamma_multiply(k), Color32::from_rgb(0x12, 0x9F, 0xC4).gamma_multiply(k));
    } else {
        p.rect(r2, radius, if response.hovered() { TRACK } else { SURFACE }, Stroke::new(1.0, TRACK), StrokeKind::Inside);
    }
    text(p, r.center().x, r.center().y, Align2::CENTER_CENTER, label, semi(if r.height() < 35.0 { 12.0 } else { 13.0 }), TEXT);
    focus_ring(p, &response, r, radius);
    response
}

fn window_button(ui: &Ui, p: &Painter, x: f32, name: &str, hover: Color32) -> Response {
    let r = Rect::from_center_size(pos2(x, 31.0), vec2(36.0, 32.0));
    let response = ui.interact(r, Id::unique(name), Sense::click());
    if response.hovered() {
        p.rect_filled(r, 8.0, hover);
    }
    focus_ring(p, &response, r, 8.0);
    response
}

/// Returns true when it was flipped.
fn toggle(ui: &Ui, p: &Painter, centre: Pos2, id: &str, on: &mut bool) -> bool {
    let r = Rect::from_center_size(centre, vec2(44.0, 24.0));
    let response = ui.interact(r.expand(6.0), Id::unique(("toggle", id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let clicked = response.clicked();
    if clicked {
        *on = !*on;
    }
    let k = ui.ctx().animate_bool(Id::unique(("anim", id)), *on);
    p.rect(r, 12.0, TRACK, Stroke::new(1.0, Color32::from_rgb(0x34, 0x3B, 0x4A)), StrokeKind::Inside);
    if k > 0.0 {
        gradient(p, r, 12.0, VIOLET.gamma_multiply(k), CYAN.gamma_multiply(k));
    }
    p.circle_filled(pos2(egui::lerp(r.left() + 12.0..=r.right() - 12.0, k), centre.y), 9.0, Color32::WHITE);
    focus_ring(p, &response, r, 12.0);
    clicked
}

/// A slider over `0..=last`. Returns the new step when it changed.
#[allow(clippy::too_many_arguments)]
fn slider(ui: &Ui, p: &Painter, x0: f32, x1: f32, y: f32, id: &str, now: usize, last: usize) -> Option<usize> {
    let r = Rect::from_min_max(pos2(x0 - 10.0, y - 14.0), pos2(x1 + 10.0, y + 14.0));
    let response = ui.interact(r, Id::unique(("slider", id)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    let (a, b) = (x0 + 10.0, x1 - 10.0);
    let mut n = now;
    if let (true, Some(at)) = (response.is_pointer_button_down_on() || response.clicked(), response.interact_pointer_pos()) {
        n = (((at.x - a) / (b - a)).clamp(0.0, 1.0) * last as f32).round() as usize;
    }
    if response.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() })
        });
        ui.input(|i| {
            n = (n + i.num_presses(Key::ArrowRight)).min(last).saturating_sub(i.num_presses(Key::ArrowLeft));
        });
    }
    let x = egui::lerp(a..=b, n as f32 / last as f32);
    let track = Rect::from_min_max(pos2(x0, y - 3.0), pos2(x1, y + 3.0));
    p.rect_filled(track, 3.0, TRACK);
    gradient(p, Rect::from_min_max(track.min, pos2(x, track.max.y)), 3.0, VIOLET, CYAN);
    p.circle_filled(pos2(x, y), 10.0, Color32::WHITE);
    p.circle_filled(pos2(x, y), if response.hovered() { 5.0 } else { 4.0 }, VIOLET);
    if response.has_focus() {
        p.circle_stroke(pos2(x, y), 13.0, Stroke::new(2.0, CYAN));
    }
    (n != now).then_some(n)
}

fn focus_ring(p: &Painter, response: &Response, r: Rect, radius: f32) {
    if response.has_focus() {
        p.rect_stroke(r.expand(2.0), radius + 2.0, Stroke::new(2.0, CYAN), StrokeKind::Outside);
    }
}

// ------------------------------------------------------------------ painting

fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

fn text(p: &Painter, x: f32, y: f32, align: Align2, s: &str, font: FontId, color: Color32) {
    p.text(pos2(x, y), align, s, font, color);
}

fn caption(p: &Painter, x: f32, y: f32, s: &str) {
    text(p, x, y, Align2::LEFT_CENTER, s, semi(11.0), SUB);
}

fn card(p: &Painter, x0: f32, y0: f32, x1: f32, y1: f32) {
    let r = Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    p.rect(r, CornerRadius::same(18), CARD, Stroke::new(1.0, BORDER), StrokeKind::Inside);
}

fn full() -> Rect {
    Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// A rounded rectangle with a diagonal gradient and soft edges.
fn gradient(p: &Painter, r: Rect, radius: f32, from: Color32, to: Color32) {
    let radius = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    let color = |at: Pos2| mix(from, to, ((at - r.min).x + (at - r.min).y) / (r.width() + r.height()));
    let half = 0.5 / p.ctx().pixels_per_point();
    let mut mesh = Mesh::default();
    mesh.colored_vertex(r.center(), color(r.center()));
    const N: u32 = 10;
    for (corner, (cx, cy)) in [(r.right(), r.bottom()), (r.left(), r.bottom()), (r.left(), r.top()), (r.right(), r.top())].into_iter().enumerate() {
        let c = pos2(cx + if corner == 0 || corner == 3 { -radius } else { radius }, cy + if corner < 2 { -radius } else { radius });
        for i in 0..=N {
            let dir = Vec2::angled((corner as f32 + i as f32 / N as f32) * PI / 2.0);
            let inner = c + dir * (radius - half);
            mesh.colored_vertex(inner, color(inner));
            mesh.colored_vertex(c + dir * (radius + half), Color32::TRANSPARENT);
        }
    }
    let count = 4 * (N + 1);
    for i in 0..count {
        let (a, b) = (1 + 2 * i, 1 + 2 * ((i + 1) % count));
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + 1, b);
        mesh.add_triangle(b, a + 1, b + 1);
    }
    p.add(Shape::mesh(mesh));
}

fn glow(p: &Painter, c: Pos2, radius: f32, color: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(c, color);
    const RINGS: u32 = 6;
    const N: u32 = 48;
    for ring in 1..=RINGS {
        let t = ring as f32 / RINGS as f32;
        for i in 0..N {
            mesh.colored_vertex(c + Vec2::angled(i as f32 / N as f32 * TAU) * radius * t, color.gamma_multiply((1.0 - t).powi(2)));
        }
    }
    for i in 0..N {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % N);
        for ring in 0..RINGS - 1 {
            let (a, b) = (1 + ring * N + i, 1 + ring * N + (i + 1) % N);
            mesh.add_triangle(a, a + N, b);
            mesh.add_triangle(b, a + N, b + N);
        }
    }
    p.add(Shape::mesh(mesh));
}

fn ring(p: &Painter, c: Pos2, radius: f32, fill: f32) {
    p.circle_stroke(c, radius, Stroke::new(12.0, Color32::from_rgb(0x1B, 0x1F, 0x29)));
    if fill < 0.004 {
        return;
    }
    let n = (fill * 120.0).ceil().max(2.0) as usize;
    let at = |i: usize| c + Vec2::angled(i as f32 / n as f32 * fill * TAU - PI / 2.0) * radius;
    let (top, bottom) = (c.y - radius, c.y + radius);
    let stroke = PathStroke::new_uv(12.0, move |_, pos| mix(VIOLET, CYAN, (pos.y - top) / (bottom - top)));
    if fill >= 0.999 {
        p.add(Shape::Path(egui::epaint::PathShape::closed_line((0..n).map(at).collect(), stroke)));
    } else {
        p.circle_filled(at(0), 6.0, mix(VIOLET, CYAN, 0.0));
        p.circle_filled(at(n), 6.0, mix(VIOLET, CYAN, (at(n).y - top) / (bottom - top)));
        p.line((0..=n).map(at).collect(), stroke);
    }
}

/// The little preview on a mode tile, drawn at twice its size for sharp screens.
fn tile_picture(mode: Mode) -> ColorImage {
    const W: usize = 288;
    const H: usize = 192;
    let hue = |h: f32, v: f32| Color32::from(egui::ecolor::Hsva::new(h.rem_euclid(1.0), 0.8, v, 1.0));
    let mut pixels = Vec::with_capacity(W * H);
    for y in 0..H {
        for x in 0..W {
            let (u, v) = (x as f32 / W as f32, y as f32 / H as f32);
            let blob = |cx: f32, cy: f32, r: f32| (1.0 - (((u - cx) * 1.5).powi(2) + (v - cy).powi(2)).sqrt() / r).clamp(0.0, 1.0);
            let base = match mode {
                Mode::Aurora => {
                    let c = mix(Color32::from_rgb(0x14, 0x12, 0x2E), VIOLET, blob(0.25, 0.3, 0.9) * 1.1);
                    mix(c, CYAN, blob(0.8, 0.75, 0.8) * 0.9)
                }
                Mode::Spectrum => hue(u * 0.8 + v * 0.12, 0.95),
                Mode::Video => {
                    let c = mix(Color32::from_rgb(0x1E, 0x29, 0x3B), Color32::from_rgb(0x10, 0x18, 0x2C), (u + v) / 2.0);
                    let (dx, dy) = (x as f32 - W as f32 / 2.0, y as f32 - H as f32 / 2.0);
                    let disc = (44.0 - dx.hypot(dy)).clamp(0.0, 1.0);
                    let play = (18.0 - (dy.abs() * 1.15 + dx * 0.9).max(-dx * 1.6 + 2.0)).clamp(0.0, 1.0);
                    mix(mix(c, Color32::from_rgb(0x56, 0x5F, 0x70), disc), Color32::WHITE, play * disc)
                }
                Mode::Blackout => {
                    // Clock digits would be unreadable this small: four dim bars and a colon read as one.
                    let on = [(0.16, 0.26), (0.30, 0.40), (0.48, 0.58), (0.62, 0.72)].iter().any(|(a, b)| u > *a && u < *b)
                        && (0.55..0.82).contains(&v);
                    let hole = [(0.185, 0.235), (0.325, 0.375), (0.505, 0.555), (0.645, 0.695)].iter().any(|(a, b)| u > *a && u < *b)
                        && ((0.59..0.665).contains(&v) || (0.705..0.78).contains(&v));
                    let colon = (0.43..0.45).contains(&u) && ((0.62..0.65).contains(&v) || (0.72..0.75).contains(&v));
                    if (on && !hole) || colon { Color32::from_rgb(0x4A, 0x55, 0x70) } else { Color32::BLACK }
                }
                Mode::ScreenOff => {
                    let (dx, dy) = (x as f32 - W as f32 / 2.0, y as f32 - H as f32 / 2.0);
                    let d = dx.hypot(dy);
                    let gap = dy < 0.0 && dx.abs() < 15.0;
                    let arc = if gap { 0.0 } else { (4.5 - (d - 36.0).abs()).clamp(0.0, 1.0) };
                    let bar = if (-46.0..-4.0).contains(&dy) { (4.5 - dx.abs()).clamp(0.0, 1.0) } else { 0.0 };
                    mix(Color32::from_rgb(0x05, 0x06, 0x08), Color32::from_rgb(0x7D, 0x88, 0xA3), arc.max(bar))
                }
            };
            // Rounded corners.
            let r = 24.0;
            let qx = ((x as f32 + 0.5 - W as f32 / 2.0).abs() - W as f32 / 2.0 + r).max(0.0);
            let qy = ((y as f32 + 0.5 - H as f32 / 2.0).abs() - H as f32 / 2.0 + r).max(0.0);
            pixels.push(base.gamma_multiply((r - qx.hypot(qy) + 0.5).clamp(0.0, 1.0)));
        }
    }
    ColorImage::new([W, H], pixels)
}

/// The app's ring logo.
fn icon() -> egui::IconData {
    const N: usize = 96;
    let mut rgba = Vec::with_capacity(N * N * 4);
    for y in 0..N {
        for x in 0..N {
            let (dx, dy) = (x as f32 + 0.5 - N as f32 / 2.0, y as f32 + 0.5 - N as f32 / 2.0);
            let d = dx.hypot(dy);
            let a = (7.5 - (d - 36.0).abs()).clamp(0.0, 1.0).max((11.0 - d).clamp(0.0, 1.0));
            let c = mix(VIOLET, CYAN, (x + y) as f32 / (2 * N) as f32);
            rgba.extend([c.r(), c.g(), c.b(), (a * 255.0) as u8]);
        }
    }
    egui::IconData { rgba, width: N as u32, height: N as u32 }
}

fn fonts(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let dir = std::env::var("WINDIR").unwrap_or("C:\\Windows".into()) + "\\Fonts\\";
    let mut list = f.families[&FontFamily::Proportional].clone();
    let fallback = list.clone();
    if let Ok(data) = std::fs::read(dir.clone() + "segoeui.ttf") {
        f.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(data)));
        list.insert(0, "segoe".into());
    }
    let mut bold = fallback;
    if let Ok(data) = std::fs::read(dir + "seguisb.ttf") {
        f.font_data.insert("segoe-semi".into(), Arc::new(FontData::from_owned(data)));
        bold.insert(0, "segoe-semi".into());
    }
    f.families.insert(FontFamily::Proportional, list);
    f.families.insert(FontFamily::Name("semi".into()), bold);
    ctx.set_fonts(f);
}

// ------------------------------------------------------------------ misc

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn minutes(m: f64) -> String {
    if m < 1.0 { format!("{:.0} sec", m * 60.0) } else { format!("{m:.0} min") }
}

/// Windows 11: rounded corners and a subtle border.
fn style_window() {
    let Some(hwnd) = ipc::find_ui() else { return };
    let set = |hwnd: HWND, what: DWMWINDOWATTRIBUTE, v: u32| unsafe {
        _ = DwmSetWindowAttribute(hwnd, what, (&raw const v).cast(), 4);
    };
    set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, 2);
    set(hwnd, DWMWA_BORDER_COLOR, 0x0030_2320);
}

/// Seconds after which Windows turns the display off by itself while plugged in, if it does.
fn windows_display_timeout() -> Option<u32> {
    unsafe {
        let mut scheme = std::ptr::null_mut();
        PowerGetActiveScheme(None, &mut scheme).ok().ok()?;
        let mut seconds = 0;
        let r = PowerReadACValueIndex(
            None, Some(scheme), Some(&GUID_VIDEO_SUBGROUP), Some(&GUID_VIDEO_POWERDOWN_TIMEOUT), &mut seconds,
        );
        _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(scheme.cast())));
        (r.0 == 0 && seconds > 0).then_some(seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_naturally() {
        assert_eq!((clock(65.0), clock(3725.0)), ("1:05".into(), "1:02:05".into()));
        assert_eq!((minutes(0.5), minutes(10.0)), ("30 sec".into(), "10 min".into()));
    }
}
