//! The lists in the window, driven by a mouse and keyboard without a display.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, PhysicalSize, SharedString, VecModel};
use yoink::{AppRow, Apps, Cand, DepRow, EdDep, Editor, Extras, GroupRow, Groups, MainWindow, PickOpt, Picker};

const W: u32 = 1100;
const H: u32 = 760;

thread_local! {
    static NOW: Cell<u64> = const { Cell::new(0) };
}

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    fn duration_since_start(&self) -> Duration {
        Duration::from_millis(NOW.with(Cell::get))
    }
}

struct Screen {
    window: Rc<MinimalSoftwareWindow>,
    ui: MainWindow,
}

impl Screen {
    fn new() -> Screen {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
        let ui = MainWindow::new().unwrap();
        window.set_size(PhysicalSize::new(W, H));
        ui.show().unwrap();
        let s = Screen { window, ui };
        s.send(WindowEvent::WindowActiveChanged(true));
        s.wait(50);
        s
    }

    /// Lets time pass, as the event loop would.
    fn wait(&self, ms: u64) {
        for _ in 0..ms.div_ceil(10) {
            NOW.with(|n| n.set(n.get() + 10));
            slint::platform::update_timers_and_animations();
        }
        // Dialogs and rows come to be as the window is drawn.
        self.draw();
        slint::platform::update_timers_and_animations();
    }

    fn draw(&self) -> slint::SharedPixelBuffer<slint::Rgb8Pixel> {
        let mut buf = slint::SharedPixelBuffer::new(W, H);
        self.window.request_redraw();
        self.window.draw_if_needed(|r| {
            r.render(buf.make_mut_slice(), W as usize);
        });
        buf
    }

    fn send(&self, e: WindowEvent) {
        self.window.dispatch_event(e);
        self.wait(10);
    }

    /// Draws the window; with `YOINK_SHOTS` set to a folder, keeps the picture there.
    fn shot(&self, name: &str) {
        let buf = self.draw();
        if let Some(dir) = std::env::var_os("YOINK_SHOTS") {
            let mut out = format!("P6\n{W} {H}\n255\n").into_bytes();
            out.extend_from_slice(buf.as_bytes());
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), out).unwrap();
        }
    }

    fn at(x: f32, y: f32) -> LogicalPosition {
        LogicalPosition::new(x, y)
    }

    fn press(&self, x: f32, y: f32) {
        self.send(WindowEvent::PointerPressed { position: Self::at(x, y), button: PointerEventButton::Left });
    }

    fn release(&self, x: f32, y: f32) {
        self.send(WindowEvent::PointerReleased { position: Self::at(x, y), button: PointerEventButton::Left });
        self.wait(400);
    }

    fn click(&self, x: f32, y: f32) {
        self.send(WindowEvent::PointerMoved { position: Self::at(x, y) });
        self.press(x, y);
        self.wait(200);
        self.release(x, y);
    }

    fn double_click(&self, x: f32, y: f32) {
        self.send(WindowEvent::PointerMoved { position: Self::at(x, y) });
        for _ in 0..2 {
            self.press(x, y);
            // Longer than the list waits to tell a press from a drag.
            self.wait(110);
            self.send(WindowEvent::PointerReleased { position: Self::at(x, y), button: PointerEventButton::Left });
        }
        self.wait(600);
    }

    fn drag(&self, x: f32, from: f32, to: f32) {
        self.send(WindowEvent::PointerMoved { position: Self::at(x, from) });
        self.press(x, from);
        for i in 1..=20 {
            self.send(WindowEvent::PointerMoved { position: Self::at(x, from + (to - from) * i as f32 / 20.0) });
        }
        self.wait(300);
        self.release(x, to);
    }

    fn wheel(&self, x: f32, y: f32, delta: f32) {
        self.send(WindowEvent::PointerScrolled { position: Self::at(x, y), delta_x: 0.0, delta_y: delta });
    }

    fn key(&self, k: impl Into<SharedString>) {
        let text = k.into();
        self.send(WindowEvent::KeyPressed { text: text.clone() });
        self.send(WindowEvent::KeyReleased { text });
        self.wait(20);
    }
}

/// The editor open with `n` files offered; what is picked is written to the cell.
fn editor(s: &Screen, n: usize) -> Rc<Cell<i32>> {
    let e = s.ui.global::<Editor>();
    let cands: Vec<Cand> = (0..n)
        .map(|i| Cand { name: format!("file-{i}.tar.gz").into(), size: "1 MB".into(), kind: "Binary".into(), unlikely: false })
        .collect();
    let picked = Rc::new(Cell::new(-1));
    e.on_pick_cand({
        let (ui, picked) = (s.ui.as_weak(), picked.clone());
        move |i| {
            picked.set(i);
            ui.unwrap().global::<Editor>().set_cand(i);
        }
    });
    e.set_editing(true);
    e.set_fetched(true);
    e.set_repo("a/b".into());
    e.set_cands(ModelRc::new(VecModel::from(cands)));
    e.set_cand(0);
    e.set_kind(1);
    e.set_shown(true);
    s.wait(50);
    picked
}

/// Inside the list of files: a row near its top, and the scrollbar's column.
const LIST_X: f32 = 600.0;
const LIST_Y: f32 = 330.0;
const LIST_BAR: f32 = 994.0;

#[test]
fn files_scroll_with_the_mouse() {
    let s = Screen::new();
    let picked = editor(&s, 60);
    s.shot("editor");
    s.click(LIST_X, LIST_Y);
    let first = picked.get();
    assert!((0..6).contains(&first), "a row at the top of the list: {first}");
    // Dragging the list moves it, and not the form around it.
    s.drag(LIST_X, LIST_Y + 100.0, LIST_Y);
    s.shot("editor-dragged");
    s.click(LIST_X, LIST_Y);
    let dragged = picked.get();
    assert!(dragged > first, "dragged from {first} to {dragged}");
    s.wheel(LIST_X, LIST_Y, -360.0);
    s.click(LIST_X, LIST_Y);
    let wheeled = picked.get();
    assert_eq!(wheeled, dragged + 10);
    // The scrollbar, to the end.
    s.drag(LIST_BAR, LIST_Y, LIST_Y + 400.0);
    s.shot("editor-end");
    s.click(LIST_X, LIST_Y);
    assert!(picked.get() > 48, "the scrollbar went to {}", picked.get());
}

#[test]
fn files_are_picked_with_the_arrow_keys() {
    let s = Screen::new();
    let picked = editor(&s, 60);
    s.key(Key::DownArrow);
    assert_eq!(picked.get(), 1);
    for _ in 0..30 {
        s.key(Key::DownArrow);
    }
    s.shot("editor-keys");
    assert_eq!(picked.get(), 31);
    // The list follows: the row picked is its last in view.
    s.click(LIST_X, LIST_Y);
    let top = picked.get();
    assert!((24..=31).contains(&top), "{top}");
    s.key(Key::End);
    assert_eq!(picked.get(), 59);
    s.key(Key::DownArrow);
    assert_eq!(picked.get(), 59);
    s.key(Key::PageUp);
    assert_eq!(picked.get(), 51);
    s.key(Key::Home);
    assert_eq!(picked.get(), 0);
    s.key(Key::UpArrow);
    assert_eq!(picked.get(), 0);
    s.shot("editor-home");
}

#[test]
fn the_picker_takes_the_arrow_keys() {
    let s = Screen::new();
    let p = s.ui.global::<Picker>();
    let options: Vec<PickOpt> = (0..40).map(|i| PickOpt { text: format!("bin/tool-{i}").into(), checked: false }).collect();
    p.set_options(ModelRc::new(VecModel::from(options)));
    let toggled = Rc::new(RefCell::new(Vec::new()));
    p.on_toggle({
        let toggled = toggled.clone();
        move |i| toggled.borrow_mut().push(i)
    });
    let confirmed = Rc::new(Cell::new(false));
    p.on_confirm({
        let confirmed = confirmed.clone();
        move || confirmed.set(true)
    });
    p.set_multi(true);
    p.set_shown(true);
    s.wait(50);
    s.key(Key::End);
    assert!(toggled.borrow().is_empty());
    s.key(" ");
    s.shot("picker");
    assert_eq!(*toggled.borrow(), [39]);
    p.set_multi(false);
    s.key(Key::UpArrow);
    assert_eq!(*toggled.borrow(), [39, 38]);
    s.key(Key::Return);
    assert!(confirmed.get());
}

/// The list with 30 apps, in sections of these lengths.
fn apps(s: &Screen, sections: &[(&str, i32, bool)]) {
    let a = s.ui.global::<Apps>();
    let rows: Vec<AppRow> = (0..30).map(|i| AppRow { name: format!("App {i}").into(), repo: "a/b".into(), ..Default::default() }).collect();
    a.set_rows(ModelRc::new(VecModel::from(rows)));
    let mut start = 0;
    let groups: Vec<GroupRow> = sections
        .iter()
        .map(|&(name, len, collapsed)| {
            start += len;
            GroupRow { name: name.into(), header: !name.is_empty(), editable: true, start: start - len, len, updates: 1, collapsed }
        })
        .collect();
    a.set_groups(ModelRc::new(VecModel::from(groups)));
    s.wait(50);
}

#[test]
fn the_app_list_scrolls_with_keys() {
    let s = Screen::new();
    apps(&s, &[("", 30, false)]);
    let edited = Rc::new(Cell::new(-1));
    s.ui.global::<Apps>().on_edit({
        let edited = edited.clone();
        move |i| edited.set(i)
    });
    let row_at = |y: f32| {
        s.double_click(300.0, y);
        edited.get()
    };
    assert_eq!(row_at(150.0), 0);
    s.key(Key::PageDown);
    assert!(row_at(150.0) > 4, "{}", edited.get());
    s.key(Key::End);
    assert_eq!(row_at(690.0), 29);
    s.key(Key::Home);
    assert_eq!(row_at(150.0), 0);
}

#[test]
fn groups_show_and_fold() {
    let s = Screen::new();
    apps(&s, &[("Audio tools", 2, false), ("Games", 20, true), ("Video", 8, false)]);
    let folded = Rc::new(Cell::new(-1));
    s.ui.global::<Apps>().on_fold({
        let folded = folded.clone();
        move |i| folded.set(i)
    });
    s.shot("groups");
    s.click(400.0, 140.0);
    assert_eq!(folded.get(), 0);
    let g = s.ui.global::<Groups>();
    let options: Vec<PickOpt> = (0..30).map(|i| PickOpt { text: format!("App {i}  (a/b)").into(), checked: i % 7 == 0 }).collect();
    g.set_options(ModelRc::new(VecModel::from(options)));
    g.set_editing(true);
    g.set_shown(true);
    s.wait(50);
    // Typed into the name; the arrow keys then go to the list.
    s.key("X");
    assert_eq!(g.get_name(), "X");
    let toggled = Rc::new(Cell::new(-1));
    g.on_toggle({
        let toggled = toggled.clone();
        move |i| toggled.set(i)
    });
    s.key(Key::DownArrow);
    s.key(Key::DownArrow);
    s.key(" ");
    s.shot("group-dialog");
    assert_eq!(toggled.get(), 0);
    assert_eq!(s.ui.global::<Apps>().get_groups().row_count(), 3);
}

#[test]
fn additional_downloads_are_an_icon_on_the_card() {
    let s = Screen::new();
    let a = s.ui.global::<Apps>();
    let dep = |file: &str, status: &str, tone| DepRow {
        label: "APK · Releases".into(),
        file: file.into(),
        installed: "v1.0".into(),
        latest: if tone == 2 { "v1.1" } else { "v1.0" }.into(),
        status: status.into(),
        tone,
        progress: -1.0,
        ..Default::default()
    };
    let main = ModelRc::new(VecModel::from(vec![DepRow { label: "AppImage · Releases".into(), ..dep("a", "up to date", 1) }]));
    let app = |name: &str, extras, tone| AppRow {
        name: name.into(),
        repo: "someone/thing".into(),
        letter: "A".into(),
        deps: main.clone(),
        extras,
        extras_tone: tone,
        extras_tip: format!("Also downloads {extras} more files").into(),
        ..Default::default()
    };
    a.set_rows(ModelRc::new(VecModel::from(vec![app("Plain", 0, 0), app("Same", 1, 0), app("Same", 3, 2), app("Same", 1, 4)])));
    a.set_groups(ModelRc::new(VecModel::from(vec![GroupRow { len: 4, ..Default::default() }])));
    let shown = Rc::new(RefCell::new(Vec::new()));
    a.on_show_extras({
        let shown = shown.clone();
        move |i| shown.borrow_mut().push(i)
    });
    s.wait(50);
    s.shot("extras-cards");
    // Along the name's line of the first two cards: only the second has it.
    for y in [146.0, 235.0] {
        for x in (100..260).step_by(20) {
            s.click(x as f32, y);
        }
    }
    let shown = shown.borrow().clone();
    assert!(!shown.is_empty() && shown.iter().all(|&i| i == 1), "{shown:?}");

    let x = s.ui.global::<Extras>();
    x.set_name("Same".into());
    let error = "GitHub answered 404: there is no such release here, or it can't be seen without a token";
    x.set_rows(ModelRc::new(VecModel::from(vec![
        dep("Thing-*-android.apk", "up to date", 1),
        DepRow { note: "a newer build (run 12) is in progress".into(), note_stands_out: true, ..dep("wear-*.apk", "update · 12 MB", 2) },
        dep("Thing-*-a-very-long-file-name-that-goes-on-and-on-universal-release.apk", error, 4),
    ])));
    x.set_shown(true);
    s.wait(50);
    s.shot("extras-dialog");
    let closed = Rc::new(Cell::new(false));
    x.on_close({
        let closed = closed.clone();
        move || closed.set(true)
    });
    s.key(Key::Escape);
    assert!(closed.get());
    x.set_shown(false);

    let _ = editor(&s, 4);
    let e = s.ui.global::<Editor>();
    let row = |detail: &str, extra| EdDep { label: "APK · Releases".into(), detail: detail.into(), extra };
    e.set_deps(ModelRc::new(VecModel::from(vec![row("Thing-*.AppImage", false), row("Thing-*.apk", true)])));
    e.set_selected(1);
    e.set_can_extra(true);
    e.set_extra(true);
    s.wait(50);
    s.shot("extras-editor");
}
