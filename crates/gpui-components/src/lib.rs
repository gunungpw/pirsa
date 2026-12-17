//! Pirsa's local GPUI components, split out of `pirsa-gpui` so the app
//! crate depends on official GPUI plus this small component layer only:
//! the runtime [`Theme`], single-line [`Input`], font-picker [`Select`],
//! vertical [`Scrollbar`], window [`Root`]/[`open_window`], smooth
//! scrolling, and the headless test-observation helpers.

mod input;
pub use input::bind_keys as bind_input_keys;
pub use input::{Input, InputEvent, InputState};

mod root;
pub use root::{Root, Tab, TabPrev, open_window};

mod scrollbar;
pub use scrollbar::Scrollbar;

mod select;
pub use select::{IndexPath, SearchableVec, Select, SelectEvent, SelectState};

mod smooth_scroll;
pub use smooth_scroll::{SmoothScroller, schedule_tick};

mod test_support;
pub use test_support::{ElementSnapshot, TestSupportExt, TestWindowExt};

mod theme;
pub use theme::Theme;
