//! Sizes in the renderer are logical pixels. Positions, monitor work areas and
//! cursor coordinates are physical pixels, including on negative-origin monitors.
use std::time::{Duration, Instant};

pub(super) type Point = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn origin(self) -> Point {
        (self.x, self.y)
    }

    pub fn contains(self, (x, y): Point) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct WorkArea {
    pub rect: Rect,
    pub scale: f64,
}

impl WorkArea {
    fn px(self, logical: i32) -> i32 {
        (logical as f64 * self.scale).round() as i32
    }

    fn fit(self, pos: Option<Point>, width: i32, height: i32, inset: i32) -> Rect {
        let area = self.rect;
        let width = self.px(width).min(area.width);
        let height = self.px(height).min(area.height);
        let max_x = area.x + area.width - width;
        let max_y = area.y + area.height - height;
        let (x, y) = pos.unwrap_or((max_x - self.px(inset), area.y + self.px(48)));
        Rect {
            x: x.clamp(area.x, max_x),
            y: y.clamp(area.y, max_y),
            width,
            height,
        }
    }

    pub fn ball(self, pos: Option<Point>) -> Rect {
        self.fit(pos, 64, 64, 20)
    }

    pub fn panel(self, pos: Option<Point>, height: i32) -> Rect {
        let max_height = (self.rect.height as f64 / self.scale).floor() as i32 - 80;
        self.fit(pos, 380, height.clamp(200, max_height.max(200)), 28)
    }

    pub fn preview(self, rows: usize) -> Rect {
        self.fit(None, 280, 44 + rows as i32 * 36, 0)
    }

    // Switch sides before clamping the target. Never move the ball to make room.
    pub fn beside(self, ball: Rect, mut target: Rect, prefer_right: bool, gap: i32) -> Rect {
        let area = self.rect;
        let left = ball.x - target.width - self.px(gap);
        let right = ball.x + ball.width + self.px(gap);
        let (first, second) = if prefer_right {
            (right, left)
        } else {
            (left, right)
        };
        let max_x = area.x + area.width - target.width;
        target.x = if (area.x..=max_x).contains(&first) {
            first
        } else {
            second.clamp(area.x, max_x)
        };
        target.y = ball.y.clamp(area.y, area.y + area.height - target.height);
        target
    }
}

#[derive(Default)]
pub(super) struct Hover {
    engaged: bool,
    outside_since: Option<Instant>,
    pub dialog: bool,
}

impl Hover {
    pub fn reset(&mut self, engaged: bool) {
        self.engaged = engaged;
        self.outside_since = None;
    }

    pub fn set_dialog(&mut self, open: bool) {
        self.dialog = open;
        self.outside_since = None;
    }

    // An explicit tray restore stays open until the pointer first enters the widget.
    pub fn next(&mut self, now: Instant, visible: bool, over_ball: bool, over_panel: bool) -> bool {
        if over_ball || over_panel {
            self.reset(true);
            return true;
        }
        if visible && self.engaged && !self.dialog {
            let since = *self.outside_since.get_or_insert(now);
            if now.duration_since(since) >= Duration::from_millis(250) {
                self.reset(false);
                return false;
            }
        }
        visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> WorkArea {
        WorkArea {
            rect: Rect {
                x: -1920,
                y: -100,
                width: 1920,
                height: 1050,
            },
            scale: 1.5,
        }
    }

    #[test]
    fn preview_flips_at_both_edges_without_moving_ball() {
        let work = area();
        let left = work.ball(Some((-2400, 2000)));
        assert_eq!(left.origin(), (-1920, 854));
        let preview = work.beside(left, work.preview(3), false, 6);
        assert_eq!(preview.origin(), (-1815, 722));
        let right = work.ball(Some((0, -100)));
        let short = work.beside(right, work.preview(1), true, 6);
        assert_eq!(short.origin(), (-525, -100));
        assert_eq!(short.height, 120);
        let all = work.beside(left, work.preview(100), false, 6);
        assert_eq!((all.y, all.height), (work.rect.y, work.rect.height));
        assert_eq!(work.beside(left, work.panel(None, 600), false, 0).x, -1824);
    }

    #[test]
    fn resident_resize_only_corrects_overflow() {
        let work = area();
        let dragged = (-950, 20);
        assert_eq!(work.panel(Some(dragged), 130).height, 300);
        assert_eq!(work.panel(Some(dragged), 600).origin(), dragged);
        let tall = work.panel(Some((-950, 800)), i32::MAX);
        assert_eq!(tall.height, 930);
        assert_eq!(tall.origin(), (-950, 20));
        assert!(tall.contains((-950, 20)));
        assert!(!tall.contains((-380, 20)));
    }

    #[test]
    fn hover_respects_tray_restore_dialog_and_reentry() {
        let mut hover = Hover::default();
        let start = Instant::now();
        let tick = |ms, visible, ball, panel, hover: &mut Hover| {
            hover.next(start + Duration::from_millis(ms), visible, ball, panel)
        };
        assert!(tick(0, true, false, false, &mut hover));
        assert!(tick(500, true, false, false, &mut hover));
        assert!(tick(550, false, true, false, &mut hover));
        assert!(tick(600, true, false, false, &mut hover));
        assert!(tick(800, true, false, true, &mut hover));
        assert!(tick(900, true, false, false, &mut hover));
        hover.set_dialog(true);
        assert!(tick(1600, true, false, false, &mut hover));
        hover.set_dialog(false);
        assert!(tick(1650, true, false, false, &mut hover));
        assert!(!tick(1900, true, false, false, &mut hover));
        assert!(!tick(2000, false, false, false, &mut hover));
    }
}
