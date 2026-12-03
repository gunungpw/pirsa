//! Remembered launcher placement: one offset per monitor, plus the monitor that
//! was used last.
//!
//! Positions are stored as an offset from the monitor's work area, so a
//! remembered spot stays valid when the taskbar, resolution, or DPI changes,
//! and each monitor keeps its own slot.

use std::collections::HashMap;

use pirsa_config::WindowMemory;
use pirsa_config::util::log;

/// A monitor's usable area in physical pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkArea {
    pub name: String,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl WorkArea {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// Saved offsets keyed by monitor device name, with the most recent monitor.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Memory {
    last: Option<String>,
    offsets: HashMap<String, (i32, i32)>,
}

impl Memory {
    pub fn last(&self) -> Option<&str> {
        self.last.as_deref()
    }

    pub fn offset(&self, monitor: &str) -> Option<(i32, i32)> {
        self.offsets.get(monitor).copied()
    }

    /// Records the offset for `monitor` and makes it the most recent one.
    pub fn remember(&mut self, monitor: &str, offset: (i32, i32)) {
        self.offsets.insert(monitor.to_owned(), offset);
        self.last = Some(monitor.to_owned());
    }

    fn from_config(data: WindowMemory) -> Self {
        Self {
            last: data.last,
            offsets: data
                .offsets
                .into_iter()
                .map(|(name, x, y)| (name, (x, y)))
                .collect(),
        }
    }

    fn to_config(&self) -> WindowMemory {
        let mut offsets: Vec<(String, i32, i32)> = self
            .offsets
            .iter()
            .map(|(name, (x, y))| (name.clone(), *x, *y))
            .collect();
        offsets.sort_by(|left, right| left.0.cmp(&right.0));

        WindowMemory {
            last: self.last.clone(),
            offsets,
        }
    }
}

/// Where to place a window of `size` on the remembered monitor.
///
/// Returns `None` when nothing is remembered or the remembered monitor is no
/// longer attached, letting the caller fall back to centering.
pub(crate) fn resolve(memory: &Memory, areas: &[WorkArea], size: (i32, i32)) -> Option<(i32, i32)> {
    let name = memory.last()?;
    let area = areas
        .iter()
        .find(|area| area.name.eq_ignore_ascii_case(name))?;
    let (offset_x, offset_y) = memory.offset(&area.name)?;

    Some((
        clamp(area.left + offset_x, area.left, area.right - size.0),
        clamp(area.top + offset_y, area.top, area.bottom - size.1),
    ))
}

/// Centers a window of `size` inside `area`.
pub(crate) fn centered(area: &WorkArea, size: (i32, i32)) -> (i32, i32) {
    (
        area.left + (area.width() - size.0) / 2,
        area.top + (area.height() - size.1) / 2,
    )
}

fn clamp(value: i32, min: i32, max: i32) -> i32 {
    // A window larger than the work area still starts at the top-left corner
    // instead of panicking on an inverted range.
    value.clamp(min, max.max(min))
}

pub(crate) fn load() -> Memory {
    Memory::from_config(pirsa_config::config::load_window())
}

pub(crate) fn save(memory: &Memory) {
    if let Err(error) = pirsa_config::config::save_window(&memory.to_config()) {
        log(format!("could not save the window position: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(name: &str, left: i32, top: i32, right: i32, bottom: i32) -> WorkArea {
        WorkArea {
            name: name.to_owned(),
            left,
            top,
            right,
            bottom,
        }
    }

    fn monitors() -> Vec<WorkArea> {
        vec![
            area("\\\\.\\DISPLAY1", 0, 0, 1920, 1040),
            area("\\\\.\\DISPLAY2", 1920, 0, 3840, 1040),
        ]
    }

    #[test]
    fn memory_round_trips_through_config() {
        let mut memory = Memory::default();
        memory.remember(r"\\.\DISPLAY1", (120, 80));
        memory.remember(r"\\.\DISPLAY2", (-30, 15));

        let restored = Memory::from_config(memory.to_config());

        assert_eq!(restored, memory);
        assert_eq!(restored.last(), Some(r"\\.\DISPLAY2"));
        assert_eq!(restored.offset(r"\\.\DISPLAY1"), Some((120, 80)));
    }

    #[test]
    fn position_restores_on_the_remembered_monitor() {
        let mut memory = Memory::default();
        memory.remember("\\\\.\\DISPLAY2", (100, 50));

        assert_eq!(resolve(&memory, &monitors(), (820, 540)), Some((2020, 50)));
    }

    #[test]
    fn offsets_are_clamped_into_the_work_area() {
        let mut memory = Memory::default();
        memory.remember("\\\\.\\DISPLAY1", (-500, 900));

        assert_eq!(resolve(&memory, &monitors(), (820, 540)), Some((0, 500)));
    }

    #[test]
    fn a_missing_monitor_falls_back_to_centering() {
        let mut memory = Memory::default();
        memory.remember("\\\\.\\DISPLAY9", (10, 10));

        assert_eq!(resolve(&memory, &monitors(), (820, 540)), None);
        assert_eq!(resolve(&Memory::default(), &monitors(), (820, 540)), None);
    }

    #[test]
    fn centering_uses_the_work_area_origin() {
        let second = &monitors()[1];

        assert_eq!(centered(second, (820, 540)), (2470, 250));
    }
}
