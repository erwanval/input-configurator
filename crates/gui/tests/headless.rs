//! Layer 3 (ADR 0012): the GUI driven headless through Slint's testing backend.

use i_slint_backend_testing::ElementHandle;

#[test]
fn main_window_shows_the_app_name() {
    i_slint_backend_testing::init_no_event_loop();
    let window = ic_gui::MainWindow::new().expect("window");
    let found: Vec<_> = ElementHandle::find_by_accessible_label(&window, "App name").collect();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].accessible_value().as_deref(), None);
}
