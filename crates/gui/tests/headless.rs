//! Layer 3 (ADR 0012): the window starts headless, with no service, and says so.

mod support;

#[test]
fn without_a_service_the_window_still_opens() {
    support::init();
    let w = ic_gui::MainWindow::new().expect("window");
    ic_gui::app::App::default().render(&w);
    assert_eq!(
        support::find(&w, "Service state")
            .accessible_value()
            .as_deref(),
        Some("Connecting to the service…")
    );
}
