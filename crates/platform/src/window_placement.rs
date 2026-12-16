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

/// Clamps a window rectangle (origin and size, physical pixels) so it lies
/// inside `area`: oversized dimensions shrink to the work area, and the
/// origin is pulled back inside. Sizes stay at least 1x1.
pub(crate) fn clamp_inside(
    area: &WorkArea,
    position: (i32, i32),
    size: (i32, i32),
) -> ((i32, i32), (i32, i32)) {
    let width = size.0.min(area.width()).max(1);
    let height = size.1.min(area.height()).max(1);
    let x = position
        .0
        .clamp(area.left, (area.right - width).max(area.left));
    let y = position
        .1
        .clamp(area.top, (area.bottom - height).max(area.top));
    ((x, y), (width, height))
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

    #[test]
    fn clamp_leaves_inside_rects_untouched() {
        let work = area(0, 0, 1920, 1040);

        assert_eq!(
            clamp_inside(&work, (100, 50), (800, 600)),
            ((100, 50), (800, 600))
        );
    }

    #[test]
    fn clamp_shrinks_oversized_and_pulls_origin_inside() {
        let work = area(0, 0, 1280, 720);

        assert_eq!(
            clamp_inside(&work, (1200, 700), (1600, 900)),
            ((0, 0), (1280, 720))
        );
        assert_eq!(
            clamp_inside(&work, (1100, 600), (800, 600)),
            ((480, 120), (800, 600))
        );
    }

    #[test]
    fn clamp_respects_negative_coordinate_monitors() {
        let work = area(-1920, 0, 0, 1040);

        assert_eq!(
            clamp_inside(&work, (100, -50), (800, 600)),
            ((-800, 0), (800, 600))
        );
    }
}
