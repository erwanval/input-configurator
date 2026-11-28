//! `input-configurator`: the GUI. Run it headless, in a virtual KWin or a test VM, never on the
//! author's desktop (AGENTS.md).

use slint::ComponentHandle;

fn main() -> Result<(), slint::PlatformError> {
    ic_gui::MainWindow::new()?.run()
}
