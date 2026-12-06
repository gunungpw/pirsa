//! Monitor work areas and window centering.

/// A monitor's usable area in physical pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkArea {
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

/// Centers a window of `size` inside `area`.
pub(crate) fn centered(area: &WorkArea, size: (i32, i32)) -> (i32, i32) {
    (
        area.left + (area.width() - size.0) / 2,
        area.top + (area.height() - size.1) / 2,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> WorkArea {
        WorkArea {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn centering_uses_the_work_area_origin() {
        let second = area(1920, 0, 3840, 1040);

        assert_eq!(centered(&second, (820, 540)), (2470, 250));
    }

    #[test]
    fn centering_works_in_negative_coordinates() {
        let left_monitor = area(-1920, 0, 0, 1040);

        assert_eq!(centered(&left_monitor, (820, 540)), (-1370, 250));
    }
}
