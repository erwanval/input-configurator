//! Layer 3 (ADR 0012): export, import, the backups list and Restore (SPEC §5.1 Export and import,
//! Backups), headless against the fake service and a fake file picker. The configuration: profile
//! "P" uses the Naga preset "Action", whose Side 1 runs macro "Roll"; the Naga's slot has DPI
//! stages. The keyboard layout is `fr` (AZERTY, `XKB_DEFAULT_LAYOUT=fr`).

mod support;

use std::cell::RefCell;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use ic_gui::app::App;
use ic_gui::client::{Client, Incoming};
use ic_gui::portal::{FilePicker, Pick, Picked, Picker};
use ic_ipc::{BackupInfo, Request};
use ic_model::icx::Icx;
use slint::ComponentHandle;

const ACTION: &str = "version = 1\nname = \"Action\"\n\n[mappings.\"side12/KEY_1\"]\naction = \"macro\"\nmacro = \"roll\"\n";
const ROLL: &str = "version = 1\nname = \"Roll\"\nsteps = [\n  { type = \"key-tap\", key = \"KEY_SPACE\", hold-ms = 30, delay-ms = 50 },\n]\n";
const DSET: &str = "version = 1\ndpi-stages = [800, 1600]\n";

/// A friend's file, made on a US layout: profile "Hades" needs preset "Souls", which needs macro
/// "Roll" (another than mine: same name), presses Ctrl+Z and switches to a profile the file
/// doesn't have. "Mine" has the id of my "Action" (an earlier import). A preset of a type I
/// don't have comes with its definition.
const FRIEND: &str = r#"version = 1
kind = "export"
created = 2026-12-01T20:00:00Z
app-version = "0.1.0"
keyboard-layout = "us"

[profiles.hades]
name = "Hades"
[profiles.hades.entries]
"razer-naga-trinity/1" = "souls"

[presets.razer-naga-trinity.souls]
name = "Souls"
[presets.razer-naga-trinity.souls.mappings."side12/KEY_1"]
action = "macro"
macro = "roll2"
[presets.razer-naga-trinity.souls.mappings."side12/KEY_2"]
action = "key"
keys = ["KEY_LEFTCTRL", "KEY_Z"]
[presets.razer-naga-trinity.souls.mappings."side12/KEY_3"]
action = "profile"
mode = "fixed"
target = "celeste"

[presets.razer-naga-trinity.n]
name = "Mine"

[presets.usb-1234-5678.fps]
name = "Pad FPS"

[macros.roll2]
name = "Roll"
steps = [
  { type = "key-tap", key = "KEY_Q", hold-ms = 30, delay-ms = 50 },
]

[types.usb-1234-5678]
name = "Pad"
kind = "controller"
generic = true
nodes = [ { role = "if0", codes = ["BTN_SOUTH"] } ]
[[types.usb-1234-5678.match]]
bus = "usb"
vid = 0x1234
pid = 0x5678
"#;

/// Answers each pick with the next path given.
#[derive(Default)]
struct FakePicker {
    answers: Mutex<Vec<PathBuf>>,
    asked: Mutex<Vec<Pick>>,
    /// The folder each pick opened in.
    starts: Mutex<Vec<Option<PathBuf>>>,
}

impl FilePicker for FakePicker {
    fn pick(&self, what: Pick, start: Option<&Path>) -> Picked {
        self.asked.lock().unwrap().push(what);
        self.starts
            .lock()
            .unwrap()
            .push(start.map(Path::to_path_buf));
        Ok(self.answers.lock().unwrap().pop())
    }
}

#[test]
fn export_import_backups_and_restore() {
    let dir = std::env::temp_dir().join(format!("ic-gui-sharing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let home = dir.join("home");
    std::fs::create_dir_all(dir.join("input-configurator")).unwrap();
    std::fs::create_dir_all(home.join("Documents")).unwrap();
    std::fs::create_dir_all(dir.join("config")).unwrap();
    // SAFETY: this test binary has one test and sets the variables before any thread reads them.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &dir);
        std::env::set_var("XDG_STATE_HOME", &dir);
        std::env::set_var("XDG_CONFIG_HOME", dir.join("config"));
        std::env::set_var("HOME", &home);
        std::env::set_var("XKB_DEFAULT_LAYOUT", "fr");
        std::env::remove_var("XKB_DEFAULT_VARIANT");
    }
    let backup_file = dir.join("before-import-2026-12-02-211402.icx");
    std::fs::write(
        &backup_file,
        FRIEND.replace("kind = \"export\"", "kind = \"before-import\"\nfull = true"),
    )
    .unwrap();
    let backups = vec![BackupInfo {
        file: "before-import-2026-12-02-211402.icx".into(),
        path: backup_file.to_string_lossy().into_owned(),
        kind: "before-import".into(),
        created: "2026-12-02T20:14:02Z".into(),
        app_version: "0.1.0".into(),
        created_by: Some("friends.icx".into()),
        full: true,
        problem: None,
    }];
    let listener = UnixListener::bind(dir.join("input-configurator").join(ic_ipc::SOCKET)).unwrap();
    let (seen_tx, seen) = mpsc::channel();
    let extra = vec![
        support::item("presets/razer-naga-trinity/n.toml", ACTION),
        support::item("macros/roll.toml", ROLL),
        support::item("device-settings/razer-naga-trinity/1.toml", DSET),
    ];
    std::thread::spawn(move || support::fake_service_full(listener, seen_tx, extra, backups));
    let next = |want: fn(&Request) -> bool| loop {
        let r = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        if want(&r) {
            break r;
        }
    };
    let (tx, rx) = mpsc::channel();
    let client = Client::start(move |m| {
        let _ = tx.send(m);
    });
    let app = Rc::new(RefCell::new(App::default()));
    let picker = Arc::new(FakePicker::default());
    app.borrow_mut().sharing.picker = Picker(picker.clone());
    for _ in 0..5 {
        let m = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let done = matches!(m, Incoming::Response { .. });
        let mut a = app.borrow_mut();
        a.incoming(m, &client);
        if done && a.data.status.is_some() && !a.data.items.is_empty() {
            break;
        }
    }
    // Takes the service's answers and the picker's until `until` holds.
    let pump = |until: &dyn Fn(&App) -> bool| {
        for _ in 0..200 {
            while let Ok(m) = rx.try_recv() {
                app.borrow_mut().incoming(m, &client);
            }
            app.borrow_mut().sharing_tick(&client);
            if until(&app.borrow()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out; dialog: {:?}", app.borrow().dialog);
    };
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.global::<ic_gui::Theme>().set_motion(false);
    ic_gui::app::wire(&w, app.clone(), client.clone());
    w.invoke_tab_changed(4);
    pump(&|a| !a.sharing.backups.is_empty());
    app.borrow().render(&w);

    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    support::activate(&w, "Settings section Backup & sharing");
    // ---- Export: from Settings, everything checked; a profile alone pulls in what it needs.
    support::activate(&w, "Export…");
    let ex = w.get_export_state();
    assert!(ex.shown);
    assert_eq!(
        ex.summary,
        "1 profile · 1 preset · 1 macro · 1 device settings"
    );
    assert_eq!(ex.folder, "~/Documents");
    support::activate(&w, "☐ Uncheck all");
    support::activate(&w, "P");
    let ex = w.get_export_state();
    assert_eq!(
        ex.summary,
        "1 profile · 1 preset · 1 macro · 0 device settings"
    );
    let row = |name: &str| {
        let rows = w.get_export_state().rows;
        (0..slint::Model::row_count(&rows))
            .filter_map(|i| slint::Model::row_data(&rows, i))
            .find(|r| r.name == name)
            .unwrap()
    };
    assert!(row("Action").locked && row("Action").checked);
    assert_eq!(row("Action").needed, "needed by “P”");
    assert_eq!(row("Roll").needed, "needed by “Action”");
    // A needed item can't be unchecked.
    support::activate(&w, "Roll");
    assert!(row("Roll").checked);
    // The default name has today's date: the snapshot shows a fixed one.
    assert!(
        w.get_export_state()
            .file
            .starts_with("input-configurator-backup-")
    );
    w.invoke_ex_file("ember".into());
    app.borrow().render(&w);
    support::assert_snapshot(&w, 1320.0, 800.0, "export-dialog");
    support::activate(&w, "Export");
    let file = home.join("Documents/ember.icx");
    let x = Icx::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        x.items.keys().cloned().collect::<Vec<_>>(),
        [
            "macros/roll.toml",
            "presets/razer-naga-trinity/n.toml",
            "profiles/p.toml"
        ]
    );
    assert!(x.types["razer-naga-trinity"].drawing.is_some());
    assert_eq!(x.keyboard_layout.as_deref(), Some("fr"));
    assert!(
        app.borrow()
            .toast
            .starts_with("Exported 3 items to ~/Documents/ember.icx")
    );
    // The same name again asks to replace.
    app.borrow_mut().open_export("all");
    app.borrow_mut().sharing.export.as_mut().unwrap().file = "ember.icx".into();
    app.borrow().render(&w);
    support::activate(&w, "Export");
    assert_eq!(w.get_export_state().confirm, "Replace");
    assert!(w.get_export_state().error.contains("already exists"));
    support::activate(&w, "Replace");
    assert!(!w.get_export_state().shown);
    // Another folder: the next export and the import picker start there (SPEC §5.1 Export).
    let elsewhere = home.join("Downloads/test");
    std::fs::create_dir_all(&elsewhere).unwrap();
    app.borrow_mut().open_export("all");
    app.borrow_mut().sharing.export.as_mut().unwrap().folder = "~/Downloads/test".into();
    app.borrow_mut().sharing.export.as_mut().unwrap().file = "t.icx".into();
    app.borrow().render(&w);
    support::activate(&w, "Export");
    assert!(elsewhere.join("t.icx").is_file());
    app.borrow_mut().open_export("all");
    assert_eq!(
        app.borrow().sharing.export.as_ref().unwrap().folder,
        "~/Downloads/test"
    );
    app.borrow_mut().sharing.export = None;

    // ---- Import: the picker gives the friend's file.
    let friend = home.join("Documents/friends.icx");
    std::fs::write(&friend, FRIEND).unwrap();
    picker.answers.lock().unwrap().push(friend.clone());
    support::activate(&w, "Import…");
    pump(&|a| a.sharing.import.is_some());
    assert_eq!(picker.asked.lock().unwrap().last(), Some(&Pick::IcxFile));
    assert_eq!(
        picker.starts.lock().unwrap().last(),
        Some(&Some(elsewhere.clone()))
    );
    // The file came from Documents: the next export starts there.
    assert_eq!(
        std::fs::read_to_string(dir.join("input-configurator/last-folder")).unwrap(),
        format!("{}\n", home.join("Documents").display())
    );
    app.borrow().render(&w);
    let im = w.get_import_state();
    assert!(im.shown);
    assert_eq!(im.conflicts, 2);
    assert!(im.layout_shown);
    assert!(im.layout_text.contains("“us”"), "{}", im.layout_text);
    let irow = |name: &str| {
        let rows = w.get_import_state().rows;
        (0..slint::Model::row_count(&rows))
            .filter_map(|i| slint::Model::row_data(&rows, i))
            .find(|r| r.name == name)
            .unwrap()
    };
    assert_eq!(irow("Mine").conflict, "Same item (from an earlier import)");
    assert_eq!(
        irow("Mine").note,
        "yours is “Action” · → imported as “Mine (copy)”"
    );
    assert_eq!(irow("Roll").conflict, "Different item with the same name");
    assert_eq!(irow("Roll").note, "→ imported as “Roll (copy)”");
    assert_eq!(irow("Roll").needed, "needed by “Souls”");
    assert!(irow("Souls").locked);
    assert!(irow("Pad FPS").info.contains("new device type"));
    support::assert_snapshot(&w, 1320.0, 800.0, "import-dialog");
    // Only conflicts.
    support::activate(&w, "Only show conflicts");
    assert_eq!(slint::Model::row_count(&w.get_import_state().rows), 3 + 2);
    support::activate(&w, "Only show conflicts");
    // Overwrite my "Action" with "Mine"; keep the same characters. Clicked with a redraw
    // between press and release, as the service's stream of the user's own click causes: the
    // row's buttons stay, so the click counts.
    support::click_across(&w, "Overwrite Mine", &|| app.borrow().render(&w));
    assert_eq!(irow("Mine").danger, "replaces yours, renamed to “Mine”");
    support::activate(&w, "Keep the same characters");
    assert!(w.get_import_state().same_chars);
    assert_eq!(w.get_import_state().confirm, "Import 5");
    support::activate(&w, "Import 5");
    let Request::Import {
        source,
        backup,
        changes,
    } = next(|r| matches!(r, Request::Import { .. }))
    else {
        unreachable!()
    };
    assert_eq!(source, "friends.icx");
    assert!(backup);
    let change = |p: &str| changes.iter().find(|c| c.path == p);
    // Overwrite keeps my id and is based on my file's version.
    let mine = change("presets/razer-naga-trinity/n.toml").unwrap();
    assert_eq!(mine.base, Some(ic_ipc::version(ACTION)));
    assert!(mine.text.as_deref().unwrap().contains("name = \"Mine\""));
    // The macro kept as a copy has a new id, and Souls points at it.
    let roll = changes
        .iter()
        .find(|c| c.path.starts_with("macros/") && c.path != "macros/roll2.toml")
        .unwrap();
    assert!(roll.text.as_deref().unwrap().contains("Roll (copy)"));
    let new_id = roll
        .path
        .trim_start_matches("macros/")
        .trim_end_matches(".toml");
    let souls = change("presets/razer-naga-trinity/souls.toml").unwrap();
    let souls_text = souls.text.as_deref().unwrap();
    assert!(souls_text.contains(new_id), "{souls_text}");
    // The missing profile target is gone (reset to Default).
    assert!(!souls_text.contains("celeste"), "{souls_text}");
    // Ctrl+Z keeps its character: on AZERTY, Z is the key QWERTY calls W (when libxkbcommon
    // can say so).
    if !ic_gui::layout::characters("us", "").is_empty() {
        assert!(souls_text.contains("\"KEY_W\""), "{souls_text}");
    }
    // The new type's definition comes along; the new profile goes at the end of the order.
    assert!(change("types/usb-1234-5678.toml").is_some());
    let settings = change("settings.toml").unwrap();
    assert!(
        settings
            .text
            .as_deref()
            .unwrap()
            .contains("profile-order = [\"p\", \"hades\"]"),
        "{:?}",
        settings.text
    );
    pump(&|a| a.dialog.is_some());
    app.borrow().render(&w);
    let d = w.get_dialog();
    assert_eq!(d.title, "Import finished");
    assert!(d.summary.contains(support::IMPORT_BACKUP), "{}", d.summary);
    assert!(
        d.warn.contains("1 button was reset to Default"),
        "{}",
        d.warn
    );
    assert!(d.warn.contains("Profile “celeste”"), "{}", d.warn);
    assert!(!w.get_import_state().shown);
    w.invoke_dialog_cancel();

    // ---- A file from a newer version is refused.
    let newer = home.join("Documents/newer.icx");
    std::fs::write(&newer, "version = 9\nkind = \"export\"\n").unwrap();
    app.borrow_mut().open_import(&newer);
    app.borrow().render(&w);
    assert_eq!(w.get_dialog().title, "Can’t import this file");
    assert!(w.get_dialog().warn.contains("newer version"));
    w.invoke_dialog_cancel();

    // ---- Settings → Backups: Restore asks, then the service restores.
    app.borrow().render(&w);
    support::activate(&w, "Settings section Backup & sharing");
    support::find(&w, "Backup before-import-2026-12-02-211402.icx");
    assert_eq!(
        slint::Model::row_data(&w.get_prefs().backups, 0)
            .unwrap()
            .what,
        "before importing friends.icx"
    );
    app.borrow_mut().toast.clear();
    app.borrow().render(&w);
    support::assert_snapshot(&w, 1320.0, 800.0, "settings-backups");
    support::activate(&w, "Restore before-import-2026-12-02-211402.icx");
    app.borrow().render(&w);
    assert_eq!(w.get_dialog().title, "Restore this backup?");
    assert!(w.get_dialog().summary.contains("2026-12-02 20:14 UTC"));
    w.invoke_dialog_confirm();
    let Request::Restore { file } = next(|r| matches!(r, Request::Restore { .. })) else {
        unreachable!()
    };
    assert_eq!(file, "before-import-2026-12-02-211402.icx");
    pump(&|a| a.toast.starts_with("Restored"));
    assert!(app.borrow().toast.contains(support::RESTORE_BACKUP));
    // Import… on a backup opens it like any file.
    support::activate(&w, "Import before-import-2026-12-02-211402.icx");
    assert!(app.borrow().sharing.import.is_some());
    support::activate(&w, "Abort");
    assert_eq!(app.borrow().toast, "Import aborted. Nothing was changed.");
    let _ = std::fs::remove_dir_all(&dir);
}
