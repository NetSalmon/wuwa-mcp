pub mod capture;
pub mod input;
pub mod window;

pub use capture::WindowsCaptureSource;
pub use input::{PostMessageInputSink, SendInputSink};
pub use window::{find_wuwa_window, list_windows};
