//! Layer 3 helpers (ADR 0012): drive the GUI headless through Slint's testing backend, by
//! accessible label (every control's label is its test handle, ADR 0011), and compare in-app
//! snapshots with reference images. Nothing appears on a screen.
//!
//! Reference images live in `tests/snapshots/<name>.png`. A missing one is written on the first
//! run; `IC_UPDATE_SNAPSHOTS=1` rewrites them all after an intended change. On a mismatch the
//! actual image and a diff are written to `target/gui-snapshots/` for review. With `CI` set (GitHub
//! runners have other fonts), snapshots are rendered but not compared.

#![allow(dead_code)] // Each test binary uses a different part of these helpers.

use std::path::{Path, PathBuf};

use i_slint_backend_testing::{
    ElementHandle, ElementRoot as _, TestingBackend, TestingBackendOptions,
};
use slint::{ComponentHandle, LogicalSize, Rgba8Pixel, SharedPixelBuffer};

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::sync::mpsc;

use ic_ipc::{
    ClientMessage, ConfigItem, Decoder, DeviceStatus, Hello, Reply, Request, Role, ServiceMessage,
    Status,
};

/// The testing backend with a real software rasteriser, so snapshots work. One per test thread.
pub fn init() {
    let backend = TestingBackend::new(TestingBackendOptions {
        mock_time: true,
        threading: false,
        renderer_name: Some("software".into()),
    });
    // A thread that already has it (a second window in one test) keeps it.
    let _ = slint::platform::set_platform(Box::new(backend));
}

/// The one element with this accessible label; fails with the labels that do exist.
pub fn find(window: &impl ComponentHandle, label: &str) -> ElementHandle {
    let mut found: Vec<_> = ElementHandle::find_by_accessible_label(window, label).collect();
    // A control and the text inside it share a label (a button and its caption): the control wins.
    let text = |e: &ElementHandle| {
        e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Text)
    };
    if found.len() > 1 && found.iter().any(|e| !text(e)) {
        found.retain(|e| !text(e));
    }
    // Text only (a marker and its caption): the outermost one.
    if found.len() > 1 && found.iter().all(text) {
        found.truncate(1);
    }
    match found.len() {
        1 => found.into_iter().next().expect("one"),
        n => panic!(
            "{n} elements labelled {label:?}; labels in the window: {:?}",
            labels(window)
        ),
    }
}

/// Every accessible label in the window, for error messages and exploratory checks.
pub fn labels(window: &impl ComponentHandle) -> Vec<String> {
    let mut out: Vec<String> = window
        .root_element()
        .query_descendants()
        .find_all()
        .into_iter()
        .filter_map(|e| e.accessible_label().map(|l| l.to_string()))
        .filter(|l| !l.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Activates a control as Enter, Space or a screen reader would (its default action).
pub fn activate(window: &impl ComponentHandle, label: &str) {
    find(window, label).invoke_accessible_default_action();
}

/// Clicks a control with the left button at its centre, as a pointer would.
pub fn click(window: &impl ComponentHandle, label: &str) {
    find(window, label).mock_single_click(slint::platform::PointerEventButton::Left);
}

/// Clicks a control at its centre with `between` run after the press, before the release: a
/// redraw there is what a streamed click of the user's own mouse causes (`rows.rs`).
pub fn click_across(window: &impl ComponentHandle, label: &str, between: &dyn Fn()) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let e = find(window, label);
    let (at, size) = (e.absolute_position(), e.size());
    let position = slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let button = PointerEventButton::Left;
    let w = window.window();
    w.dispatch_event(WindowEvent::PointerMoved { position });
    w.dispatch_event(WindowEvent::PointerPressed { position, button });
    between();
    w.dispatch_event(WindowEvent::PointerReleased { position, button });
}

/// Moves the pointer over a control's centre, lets the tooltip delay pass, and returns the
/// tooltip then shown, if any.
pub fn hover(window: &impl ComponentHandle, label: &str) -> Option<String> {
    let e = find(window, label);
    let (at, size) = (e.absolute_position(), e.size());
    let position = slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
    tooltip(window)
}

/// The tooltip shown once the delay has passed, if any.
pub fn tooltip(window: &impl ComponentHandle) -> Option<String> {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(600));
    ElementHandle::find_by_accessible_label(window, "Tooltip")
        .next()
        .and_then(|e| e.accessible_value())
        .map(|v| v.to_string())
}

/// Compares the window, at this size, with `tests/snapshots/<name>.png`.
pub fn assert_snapshot(window: &impl ComponentHandle, width: f32, height: f32, name: &str) {
    window.window().set_size(LogicalSize::new(width, height));
    window.show().expect("show");
    let shot = window.window().take_snapshot().expect("snapshot");
    window.hide().expect("hide");
    // CI machines have other fonts: there the snapshot is only rendered (a crash still fails),
    // and the comparison stays a check on the reference machine.
    if std::env::var_os("CI").is_some() {
        return;
    }
    let reference = snapshots_dir().join(format!("{name}.png"));
    let update = std::env::var_os("IC_UPDATE_SNAPSHOTS").is_some_and(|v| v == "1");
    if update || !reference.exists() {
        write_png(&reference, &shot);
        return;
    }
    let expected = read_png(&reference);
    let out = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .unwrap_or(Path::new("target"))
        .join("gui-snapshots");
    if let Err(why) = compare(&shot, &expected) {
        std::fs::create_dir_all(&out).expect("snapshot output folder");
        write_png(&out.join(format!("{name}.actual.png")), &shot);
        if let Some(diff) = diff_image(&shot, &expected) {
            write_png(&out.join(format!("{name}.diff.png")), &diff);
        }
        panic!(
            "snapshot `{name}` differs: {why}. Review {} (and .diff.png); if the change is intended, \
             rerun with IC_UPDATE_SNAPSHOTS=1",
            out.join(format!("{name}.actual.png")).display()
        );
    }
}

/// Pixels whose channels differ by more than this count as different (anti-aliasing noise).
const CHANNEL_TOLERANCE: u8 = 24;
/// At most this share of different pixels (font hinting varies slightly between machines).
const MAX_DIFFERENT: f64 = 0.002;

fn compare(
    actual: &SharedPixelBuffer<Rgba8Pixel>,
    expected: &SharedPixelBuffer<Rgba8Pixel>,
) -> Result<(), String> {
    if (actual.width(), actual.height()) != (expected.width(), expected.height()) {
        return Err(format!(
            "size {}x{}, expected {}x{}",
            actual.width(),
            actual.height(),
            expected.width(),
            expected.height()
        ));
    }
    let different = actual
        .as_slice()
        .iter()
        .zip(expected.as_slice())
        .filter(|(a, e)| !close(a, e))
        .count();
    let share = different as f64 / actual.as_slice().len().max(1) as f64;
    if share > MAX_DIFFERENT {
        return Err(format!("{different} pixels ({:.2} %)", share * 100.0));
    }
    Ok(())
}

fn close(a: &Rgba8Pixel, e: &Rgba8Pixel) -> bool {
    [(a.r, e.r), (a.g, e.g), (a.b, e.b), (a.a, e.a)]
        .iter()
        .all(|(x, y)| x.abs_diff(*y) <= CHANNEL_TOLERANCE)
}

/// Different pixels in red over a faded copy of the expected image.
fn diff_image(
    actual: &SharedPixelBuffer<Rgba8Pixel>,
    expected: &SharedPixelBuffer<Rgba8Pixel>,
) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    if (actual.width(), actual.height()) != (expected.width(), expected.height()) {
        return None;
    }
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(actual.width(), actual.height());
    for ((o, a), e) in out
        .make_mut_slice()
        .iter_mut()
        .zip(actual.as_slice())
        .zip(expected.as_slice())
    {
        *o = if close(a, e) {
            let g = (u16::from(e.r) + u16::from(e.g) + u16::from(e.b)) / 6 + 128;
            let g = g.min(255) as u8;
            Rgba8Pixel::new(g, g, g, 255)
        } else {
            Rgba8Pixel::new(255, 0, 0, 255)
        };
    }
    Some(out)
}

fn snapshots_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots")
}

fn write_png(path: &Path, image: &SharedPixelBuffer<Rgba8Pixel>) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
    let file = std::fs::File::create(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(file), image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(image.as_bytes()).expect("png data");
}

fn read_png(path: &Path) -> SharedPixelBuffer<Rgba8Pixel> {
    let file = std::fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().expect("png info");
    let (width, height) = (reader.info().width, reader.info().height);
    let mut buf = vec![0; reader.output_buffer_size().expect("png size")];
    let info = reader.next_frame(&mut buf).expect("png frame");
    assert_eq!(
        info.color_type,
        png::ColorType::Rgba,
        "{}: not RGBA",
        path.display()
    );
    SharedPixelBuffer::clone_from_slice(&buf[..info.buffer_size()], width, height)
}

pub const PRESET: &str = "version = 1\nname = \"Action\"\n";

/// The step the fake service says an undo or a redo took.
pub const UNDONE: &str = "Wheel click → Q";

/// What the fake service's recorder sends back on Stop.
pub const RECORDED: &str = "version = 1\nname = \"\"\nsteps = [\n  { type = \"key-tap\", key = \"KEY_W\", hold-ms = 120, delay-ms = 180 },\n  { type = \"click\", button = \"BTN_LEFT\", hold-ms = 60, delay-ms = 0 },\n]\n";

pub fn item(path: &str, text: &str) -> ConfigItem {
    ConfigItem {
        path: path.into(),
        version: ic_ipc::version(text),
        text: Some(text.into()),
        problem: None,
        last_good: false,
    }
}

/// A fake service on a real socket (ADR 0014): answers like the service and reports every request it gets.
pub fn fake_service(listener: UnixListener, seen: mpsc::Sender<Request>) {
    fake_service_with(listener, seen, Vec::new());
}

/// [`fake_service`], with more configuration items.
pub fn fake_service_with(
    listener: UnixListener,
    seen: mpsc::Sender<Request>,
    extra: Vec<ConfigItem>,
) {
    fake_service_full(listener, seen, extra, Vec::new());
}

/// What the fake service says it saved before an import or a restore.
pub const IMPORT_BACKUP: &str = "before-import-2026-12-07-120000.icx";
pub const RESTORE_BACKUP: &str = "before-restore-2026-12-07-120500.icx";

/// [`fake_service_with`], with a backups list. An import answers [`IMPORT_BACKUP`], a restore
/// [`RESTORE_BACKUP`].
pub fn fake_service_full(
    listener: UnixListener,
    seen: mpsc::Sender<Request>,
    extra: Vec<ConfigItem>,
    backups: Vec<ic_ipc::BackupInfo>,
) {
    let (mut s, _) = listener.accept().unwrap();
    s.write_all(
        Hello::new(Role::Service, env!("CARGO_PKG_VERSION"))
            .to_line()
            .as_bytes(),
    )
    .unwrap();
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    while b[0] != b'\n' {
        s.read_exact(&mut b).unwrap();
        line.push(b[0]);
    }
    assert_eq!(
        Hello::parse(&String::from_utf8(line).unwrap())
            .unwrap()
            .role,
        Role::Gui
    );
    let mut dec = Decoder::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = s.read(&mut buf).unwrap();
        if n == 0 {
            return;
        }
        dec.push(&buf[..n]);
        while let Some(m) = dec.message::<ClientMessage>().unwrap() {
            let reply = match &m.body {
                Request::Config => Reply::Config {
                    items: [
                        item(
                            "profiles/p.toml",
                            "version = 1\nname = \"P\"\n\n[entries]\n\"razer-naga-trinity/1\" = \"n\"\n",
                        ),
                        item("presets/razer-naga-trinity/n.toml", PRESET),
                    ]
                    .into_iter()
                    .chain(extra.iter().cloned())
                    .collect(),
                },
                Request::Status => Reply::Status(Status {
                    profile_id: Some("p".into()),
                    devices: vec![DeviceStatus {
                        type_id: "razer-naga-trinity".into(),
                        slot: 1,
                        status: "Remapped".into(),
                        preset_id: Some("n".into()),
                        ..DeviceStatus::default()
                    }],
                    ..Status::default()
                }),
                // Where the cursor is (the KWin bridge).
                Request::Cursor => Reply::Cursor { x: 1612, y: 448 },
                Request::Backups => Reply::Backups {
                    backups: backups.clone(),
                },
                Request::Import { .. } => Reply::Imported {
                    backup: Some(IMPORT_BACKUP.into()),
                    versions: Vec::new(),
                },
                Request::Restore { .. } => Reply::Restored {
                    backup: RESTORE_BACKUP.into(),
                },
                // The GUI recorder's Stop: two recorded steps.
                Request::StopRecording => Reply::Recorded {
                    macro_toml: RECORDED.into(),
                },
                Request::Undo | Request::Redo => Reply::Undone {
                    label: UNDONE.into(),
                    focus: None,
                },
                _ => Reply::Applied {
                    versions: Vec::new(),
                },
            };
            s.write_all(&ic_ipc::encode(&ServiceMessage::Response {
                id: m.id,
                result: Ok(reply),
            }))
            .unwrap();
            seen.send(m.body).unwrap();
        }
    }
}
