//! The band of the window that what floats over the page (a link's card, the
//! format bar, the slash menu) may cover, and where a box goes in it beside
//! a line of text.
use crate::platform::Document;

/// The least gap between a floating box and the window's edges.
const MARGIN: f64 = 8.0;

/// The gap between a floating box and the bar above it.
const BAR_GAP: f64 = 6.0;

/// A band of the window, in client coordinates: from `top` down to `bottom`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Band {
    pub top: f64,
    pub bottom: f64,
}

impl Band {
    /// The band of `doc`'s window a box floating over the page may cover:
    /// below the bar at the top and above the window's bottom. On a phone
    /// (`phone`) the bar at the top is the phone's (`doc-bar`), and the
    /// tools float over the bottom (`note-bottom`) with what the notebook
    /// has to say, above the keyboard; elsewhere the tools are the bar at
    /// the top (`mode-bar`).
    pub(crate) fn of(doc: &Document, phone: bool) -> Self {
        let rect = |id: &str| doc.get_element_by_id(id).and_then(|n| doc.get_client_bounding_rect(n));
        let top = rect(if phone { "doc-bar" } else { "mode-bar" }).map_or(0.0, |r| r.y + r.height) + BAR_GAP;
        // A phone's browser lays the page out taller than the part it shows
        // while its toolbar is out: what floats at the bottom can be below it.
        let window = f64::from(doc.viewport().logical_size().1) - MARGIN;
        let floor = if phone { rect("note-bottom").map(|r| r.y) } else { None };
        Self { top: top.max(MARGIN), bottom: floor.map_or(window, |y| y.min(window)) }
    }

    /// The tallest box the band holds.
    pub(crate) fn height(self) -> f64 {
        (self.bottom - self.top).max(0.0)
    }

    /// Whether any of a line from `top` to `bottom` shows in the band.
    pub(crate) fn shows(self, top: f64, bottom: f64) -> bool {
        bottom > self.top && top < self.bottom
    }

    /// Where a box `height` tall goes beside a line from `top` to `bottom`,
    /// `gap` away: below it where it fits, else above it, else on the side
    /// with more room. Its top, and whether it went below. The box stays in
    /// the band, its top showing when it is taller than the band.
    pub(crate) fn beside(self, top: f64, bottom: f64, height: f64, gap: f64) -> (f64, bool) {
        let below = bottom + gap;
        let above = top - gap - height;
        let goes_below = below + height <= self.bottom || (above < self.top && self.bottom - bottom >= top - self.top);
        let y = if goes_below { below } else { above };
        (y.min(self.bottom - height).max(self.top), goes_below)
    }
}

#[cfg(test)]
mod tests {
    use super::Band;

    /// An iPhone's band with the keyboard up: under its bar, over its tools.
    const PHONE: Band = Band { top: 62.0, bottom: 428.0 };

    #[test]
    fn a_box_goes_below_its_line_where_it_fits_else_above() {
        assert_eq!(PHONE.beside(100.0, 120.0, 140.0, 4.0), (124.0, true));
        assert_eq!(PHONE.beside(380.0, 400.0, 140.0, 4.0), (236.0, false));
    }

    /// Where it fits on neither side, it takes the side with more room and
    /// stays in the band, over the line rather than over the tools.
    #[test]
    fn a_box_that_fits_on_neither_side_stays_in_the_band() {
        let (y, below) = PHONE.beside(234.0, 254.0, 222.0, 4.0);
        assert!(below && y + 222.0 <= PHONE.bottom && y >= PHONE.top, "{y}");
        let (y, below) = PHONE.beside(280.0, 300.0, 222.0, 4.0);
        assert!(!below && y >= PHONE.top && y + 222.0 <= PHONE.bottom, "{y}");
    }

    #[test]
    fn a_box_taller_than_the_band_shows_its_top() {
        assert_eq!(PHONE.beside(200.0, 220.0, 500.0, 4.0).0, PHONE.top);
    }

    #[test]
    fn a_line_under_a_bar_does_not_show() {
        assert!(!PHONE.shows(20.0, 50.0) && !PHONE.shows(440.0, 460.0));
        assert!(PHONE.shows(50.0, 70.0) && PHONE.shows(420.0, 440.0));
    }
}
